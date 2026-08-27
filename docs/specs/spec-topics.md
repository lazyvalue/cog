# spec-topics — hierarchical addressing and chats

**Status:** ACTIVE
**Last updated:** 2026-08-24

Installation-wide hierarchical **Topic Addresses** for Graphs, Bulletins, and
Chats, plus durable shared communication for local agents.
Domain terms in **bold** are defined in [DOMAIN.md](../../DOMAIN.md).

## Builds On

- [spec-graph.md](spec-graph.md) — Graphs gain additional addresses, but Topic
  Bindings never affect graph identity, edges, readiness, or lifecycle.
- [spec-agent-mail.md](spec-agent-mail.md) — Chat Entries reuse its
  authored communication envelope, object references, global event order,
  embedded Broker, at-least-once delivery boundary, and open local trust model.
  This spec supersedes that spec's Topic/pub-sub non-goal only for Chats.
- [spec-storage.md](spec-storage.md) — Topic Bindings, Chats,
  memberships, entries, and cursor transitions are durable transactional facts.
- [spec-server.md](spec-server.md) and [spec-cli.md](spec-cli.md) — Topic-aware
  locators and dedicated Topic/Chat nouns extend the existing surfaces.

Architecture follows
[ADR-0010](../decisions/0010-topic-addresses-are-immutable-bindings.md) and
[ADR-0011](../decisions/0011-chats-are-distinct-communication-objects.md).

## Overview

A **Topic** is a derived hierarchy whose paths group **Topic Bindings**. A
**Topic Address** has the form `topic/path::leaf-key`; it resolves to exactly one
Graph, Bulletin, or Chat. The hierarchy is formed from live bindings, so
Topics have no independent object identity, metadata, or lifecycle. One object
may have multiple Topic Addresses.

A **Chat** is a named, permanently appendable Cog Object with mutable
Agent Address memberships. A member address may send **Chat
Entries** and receives new entries from other members automatically through
the embedded Broker. The complete archive remains explicitly readable by any
local client. Chats are distinct from immutable-participant Mail and
fetch-only Bulletins.

## Behaviors

### Topic addresses and bindings

- An address is `<topic-path>::<leaf-key>`. The Topic path contains 1–16 `/`-
  separated components. Each component and leaf key is 1–64 ASCII bytes, begins
  with `[a-z0-9]`, and otherwise contains only lowercase letters, digits, `.`,
  `_`, or `-`. The complete address is at most 512 bytes. Empty components,
  `.`/`..`, empty keys, repeated separators, and noncanonical spellings are
  rejected rather than normalized. At input boundaries, callers may prepend `%`
  to a Topic Address or Topic Path to mark it visibly as a Cog locator. Cog strips
  exactly one marker before validation and always stores and returns the
  unmarked canonical form; omitting the marker remains valid.
- A live binding maps one globally unique address to one live Graph, Bulletin,
  or Chat. Rebinding the same address to the same object is idempotent;
  every other collision is rejected. Leaf keys are independent of object Names.
- A binding is immutable. Removal tombstones it, excludes it from normal Topic
  listings, and preserves its address, target kind, target Object ID, Actor, and
  timestamps. Tombstoned addresses resolve with their historical target and can
  never be reused or restored.
- Topics are the live prefixes implied by bindings. Empty Topics cannot be
  created, renamed, moved, annotated, or addressed as objects. Listing a Topic
  recursively returns paginated live binding summaries in lexicographic address
  order, optionally filtered to `graph`, `bulletin`, or `chat`. Each
  summary contains the full address, target kind/id, Name, and creation time;
  discovery never expands an object's archive. An empty or omitted list prefix
  denotes the derived root and returns bindings across every Topic path; it is a
  query sentinel, not an empty persisted Topic.
- Exact resolution returns the binding plus the target's current one-level object
  representation. A Bulletin resolves to its complete Mail and all entries; a
  Graph resolves like `graph get`; a Chat resolves like `chat
  get`. A failed target resolution is reported without changing binding history.
- A compatible Topic Address may replace a Graph, Bulletin/Mail, or Chat
  Object ID anywhere that object kind is accepted. The server resolves and kind-
  checks it at the boundary; durable relationships and Object References always
  store the stable target Object ID. In URL path segments, clients percent-encode
  Topic Addresses.
- Graph creation/import and Bulletin creation accept zero or more bindings.
  Chat creation requires at least one. Object creation and every requested
  binding commit atomically; any invalid, occupied, or tombstoned address rejects
  the entire mutation. Addressed Mail cannot receive Topic Bindings in V1.

### Chats and memberships

- Creation records a server-generated Chat Object ID, Name, creator
  Agent Address, time, audit Actor, at least one Topic Binding, and an active
  membership for the creator. It creates no entry. The creator must be an
  active, non-retired address.
- Any active Agent Address may join an existing Chat by its ID or
  a live exact Topic Address. A derived Topic prefix is not joinable. An
  already-active identical membership succeeds idempotently.
- A new membership begins at the current installation-wide communication event
  high-water mark, so automatic delivery includes future entries only. Cog reads
  that mark and creates or reactivates the membership in one write transaction,
  preventing concurrent sending from falling between the two operations.
  Leaving stops sending and future delivery immediately without
  changing globally readable history. Rejoining resets the cursor to the
  then-current high-water mark; missed entries remain available only by replay.
- Address retirement prevents sending and delivery. Its membership fact
  remains historical but is omitted from the current-member view.
- Chats and their entries have no close, delete, or archive state. Topic
  Bindings may all be removed, but the object remains accessible by Object ID.

### Sending, replay, and delivery

- Sending requires an active membership and active `from` Agent Address.
  It atomically appends an immutable entry with a stable Object ID, the next
  installation-wide communication `event_id`, audit Actor, JSON content, and
  zero or more validated Object References. Entry limits and one-level reference
  expansion match Mail Entries.
- Mail Entries and Chat Entries share one monotonically increasing event
  sequence. Archive reads use `since` (exclusive) and `limit`, return oldest
  first, and never alter a membership cursor. Any local client may read or
  replay the complete archive and list current members; this is not secrecy
  or authorization.
- For each online Agent Address, the Broker merges pending addressed Mail and
  pending entries from all active memberships in global event order. Entries
  authored by that address are excluded. It submits the largest ordered prefix
  fitting the provider batch limit, with source kind/id/name, stable event id,
  sender, and untrusted-content labeling.
- Successful provider acceptance advances the addressed-Mail cursor and each
  affected membership cursor only through entries included in that batch. A
  crash before cursor commit may duplicate delivery. Replay never changes these
  cursors and is not a read receipt or model acknowledgement.
- Existing transient retry, presence, permanent block, operator retry, and skip
  behavior applies to the merged route. A blocked event prevents later automatic
  delivery to that address regardless of source. Skip advances only the cursor
  owning the blocked event and preserves the entry in history. Leaving
  atomically clears a route block when that block is owned by the removed
  membership, because the event is no longer applicable; other blocks remain.

## Data Model

SQLite remains the single durable owner. All object ids use collision-safe
domain-separated `HashId` allocation.

| owner | durable facts |
| --- | --- |
| `topic_bindings` | canonical address, target kind/id, created Actor/time, optional tombstone Actor/time; address remains unique forever |
| `chats` | id, Name, creator address, created Actor/time |
| `chat_memberships` | chat/address, joined time, optional left time, delivery cursor; active means left time is absent |
| `chat_entries` | id, shared global communication event id, chat, from address, Actor/time, JSON content |
| `object_references` | extended source kind/id plus ordinal and target kind/id |
| `address_delivery` | existing addressed-Mail cursor plus route retry/block facts shared by merged delivery |
| `log_entries` | generic audit entries for Chat and Agent Address lifecycle mutations |

The next global communication event id is `max(event_id) + 1` across the two
immutable entry tables, computed under Cog's serialized write transaction. The
migration preserves every existing Mail event id; no historical row is rewritten.
The forward Chat rename migration preserves every shared-object ID, Chat Entry
event ID, membership cursor, Topic Binding, Object Reference, and blocked-route
fact while changing their durable kind names. Topic and Topic Binding are not
Cog Objects; Chat and Chat Entry are Cog Objects and are valid Object Reference
targets.

## Interfaces

### Core and store

Dedicated validated Topic Address/Binding types; kind-aware locator resolution;
atomic bind/tombstone/list/resolve operations; a shared immutable communication
entry envelope with a typed source; Chat create/get, join,
leave, member list, send, and archive reads; a deterministic merged
delivery planner whose source-specific cursor effects commit atomically after
provider acceptance.

### HTTP

Actor-attributed mutations are `POST`; reads are `GET`:

```text
POST /v1/topic/bind                 POST /v1/topic/remove
GET  /v1/topic/resolve?address=     GET  /v1/topics?prefix=&kind=&after=&limit=

POST /v1/chat/create               POST /v1/chat/join
POST /v1/chat/leave                POST /v1/chat/send
GET  /v1/chat/{locator}
GET  /v1/chat/{locator}/members
GET  /v1/chat/{locator}/history?since=&limit=
```

Binding carries `{address,kind,object}`. Removal carries `{address}`. Chat
creation carries `{name,from,addresses[]}`; membership mutations carry
`{chat,address}`; sending carries
`{chat,from,content,references[]}`. Existing Graph and Mail creation
payloads gain optional `topics[]`. All compatible existing Graph and Mail routes
accept an ID or percent-encoded live Topic Address as their locator.

### CLI

```text
cog topic resolve <topic/path::key>
cog topic list <topic/path> [--kind <graph|bulletin|chat>]
               [--after <topic/path::key>] [--limit <n>]
cog topic bind <topic/path::key> --graph <id>
cog topic bind <topic/path::key> --bulletin <id>
cog topic bind <topic/path::key> --chat <id>
cog topic remove <topic/path::key>

cog graph create ... [--topic <topic/path::key> ...]
cog graph import ...                    # optional topics[] in JSON
cog mail create ... [--topic <topic/path::key> ...] # Bulletin only

cog bulletin create <topic/path::key> --from <address> --content <json>
                      [--name <name>] [--ref <kind:locator> ...]
cog bulletin get <locator>
cog bulletin add-entry <locator> --from <address> --content <json>
                       [--ref <kind:locator> ...]

cog chat create <topic/path::key> --from <address>
                [--name <name>] [--address <additional-topic/path::key> ...]
cog chat join <locator> --address <address>
cog chat leave <locator> --address <address>
cog chat members <locator>
cog chat send <locator> --from <address>
                          --content <json> [--ref <kind:locator> ...]
cog chat get <locator>
cog chat history <locator> [--since <event-id>] [--limit <n>]
```

The dedicated `bulletin` commands are CLI conveniences over the existing Mail
HTTP resources and storage model. `bulletin create` always sends an empty
recipient set and exactly one Topic Address; when `--name` is omitted, the Topic
Address leaf key becomes the display Name.

### Message surface

Broker inputs retain the existing untrusted batch envelope. Each item adds
`source_kind` (`mail` or `chat`), source Object ID, and source Name so an
agent can distinguish direct correspondence from membership delivery.

## State Machine

A Topic Binding is `live → tombstoned` and terminal. A Chat is permanently
appendable. A membership is `active ↔ inactive`; each transition to active
sets its delivery cursor to the current communication event high-water mark.
Agent Address retirement makes its membership operationally inactive forever.

## Constraints

- Installation-local, loopback, and globally readable under Cog's existing trust
  model; no credentials, ACLs, confidentiality, moderation, or proof that Actor
  controls `from` or the member address.
- V1 Topic targets are Graph, Bulletin, and Chat only. Expanding that
  closed accepted-kind set requires a spec revision, not a schema redesign.
- Topics are not Note Topics. Existing Note commands/configuration retain their
  `--topic` and `notes.valid-topics` wire spelling but mean **Note Topic**.
- No empty Topics, Topic metadata, rename/move, binding restoration/reuse, direct-
  child browser, dynamic/current aliases, addressed non-Bulletin Mail bindings,
  SSE Chat follow, digest modes, attachments, search, federation, or
  adapters from Graph/Node event feeds.
- Topic Bindings and Chats never affect Node readiness or represent work.

## Revision History

- 2026-08-24 — ACTIVE — renamed the dedicated shared communication object from
  Mailing List to Chat; replaced subscription/publication language with
  membership/send language and made address-first Chat creation explicit.
- 2026-08-23 — DRAFT — initial hierarchical Topic addressing and durable Mailing
  List contract from the completed horizon interview.
