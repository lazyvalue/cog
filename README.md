# cog

Agent work orchestration. A server (`cogd`) plus a client (`cog`) for running work
through parameterized, mutable **graphs** of tasks, with a durable record of how
execution deviates from the plan.

This README is written for **agents** wiring cog into skills and workflows. It is a
command reference and a set of copy-paste workflows. For design detail see
`docs/specs/`; for the vocabulary see `DOMAIN.md`.

---

## Mental model

- **Graph** — one named body of work: a directed acyclic set of **nodes** joined
  by **edges**. Its human-readable **name** appears in renders; its id remains the
  stable machine reference. Every graph has a single **omega** node (the sink) it
  completes by closing.
- **Node** — a unit of work. Carries a **name** (display label), opaque **content**
  (its input — cog never reads it), a **status**, an append-only **log**, and an
  optional **output** (its result, set at close).
- **Edge** — a directional dependency `from → to`: `to` is not workable until `from`
  closes.
- **Reachable / Ready** — a node is *reachable* when every predecessor is closed;
  *ready* when reachable, open, and not an island. **The ready set is the
  parallelizable frontier** — exactly what can run now.
- **Frontier (fN)** — a node's longest dependency chain from a root: the parallel
  wave it can first run in. Surfaced by `graph render`.
- **Output / Inputs** — a node attaches an opaque JSON **output** when it closes; a
  successor reads its **inputs** (predecessors' outputs). Pull model; cog routes,
  never interprets.
- **Note** — an operator-authored log entry on a graph or node, tagged with a
  configured **topic** and carrying opaque JSON. The curated channel for
  decisions, deviations, progress, and evidence.
- **Agent Address / Mail** — a durable local route to a Codex or Claude provider
  session, and installation-wide append-only communication between those routes.
  Addressed Mail is broker-delivered; zero-recipient **Bulletins** are fetched.
- **Topic Address / Chat** — an immutable hierarchical address such as
  `project23/migrations::plan`, and a shared append-only communication object
  whose current members send and receive future entries automatically. Prefix a
  locator with `%` when you want it to read visibly as a Cog path;
  `%project23/migrations::plan` and the unmarked form resolve identically.
- **Object Reference** — a typed `{kind,id}` link in a Mail Entry to a Graph,
  Node, Edge, Log Entry, Mail, Mail Entry, Chat, Chat Entry, or
  Agent Address. Reads resolve the target's current state without adding graph
  dependency semantics.
- **Lease** — the expiry on a claim. A claimed node whose lease passes without a
  heartbeat is reclaimed to open, so a dead worker never holds a node forever.
- **Installation Event Feed** — one durable global mutation cursor for UI and
  agent integrations. Events carry entity, Graph, Agent Address, and Topic
  Address invalidation metadata and can be replayed or followed over SSE.
- **Sealed / Prototype** — operator flags on a graph: *sealed* rejects all mutation;
  a *prototype* can be cloned to seed new graphs.

---

## Setup

```sh
# 1. Use the operator-owned server (owns SQLite; binds 127.0.0.1:7666).
# Repository agents never start, stop, restart, or signal cogd.

# 2. Point the client at it (any one of):
export COG_ADDR=http://127.0.0.1:7666      # env
cog --server http://127.0.0.1:7666 …       # flag
# or a .cog.config discovered upward from the cwd (KDL):
#   client {
#       url "http://127.0.0.1:7666"
#       actor "my-agent"
#   }
#   notes {
#       valid-topics "decision" "progress" "deviation" "blocker" "authorization" "finding" "verification" "review" "deployment"
#   }
#   agent-mail {
#       entry-max-bytes 65536
#       batch-max-bytes 262144
#       coalesce-ms 30000
#       max-delay-ms 60000
#       presence-lease-ms 60000
#       presence-renew-ms 20000
#       retry-base-ms 1000
#       retry-max-ms 60000
#       completion-timeout-ms 1800000
#       codex-command "codex" "app-server"
#       codex-endpoint "stdio://"
#       claude-command "claude"
#       # offline-retire-ms 86400000
#   }

# 3. Check it is up.
curl -s $COG_ADDR/v1/health                # {"status":"ok",...}
```

**Actor.** Mutations are attributed to an **actor** — set `--actor <id>` or
`COG_ACTOR`, else it defaults to the OS user. Use a stable agent id so the log and
notes say who did what.

**Valid note topics.** `cogd` discovers the same nearest `.cog.config` from its
startup directory and loads `notes.valid-topics` once at startup. When present,
the setting is an exact, case-sensitive allowlist for new graph and node note
writes from every client, including direct HTTP callers. Omit the `notes` block
to leave topics unrestricted; use `valid-topics` with no values to reject all
note writes. Invalid or duplicate configured topics fail startup, and config
changes require restarting `cogd`.

**Agent Mail configuration.** The optional `agent-mail` block controls entry and
provider-batch byte limits, the 30-second quiet / 60-second maximum coalescing
window, provider-completion timeout, presence lease/renew intervals, capped
delivery retry, provider commands, and optional automatic retirement after a
provider failure remains offline for a grace period. `cogd` embeds the broker
and owns the provider processes and input channels; bindings store no
credentials. Configuration changes take effect when the operator next restarts
`cogd`.

**Database upgrades.** `cogd` applies forward-only SQLite migrations when it
opens the database. Historical migration `0008_topics_mailing_lists.sql` added
hierarchical Topic Bindings and the original shared communication object;
`0009_chat_rename.sql` renames that object to Chat while preserving object IDs,
event IDs, memberships, bindings, and references. `0010_installation_events.sql`
adds the durable installation-wide mutation cursor. `0011_delivery_attempts.sql`
adds durable coalescing windows and completion-gated provider attempts. Upgrade
by rebuilding the binaries and restarting the one operator-owned `cogd`; never
run a competing server against the same database.
Confirm the replacement with `/v1/health` before using newly added commands.

Inspect the policy actually loaded by the running server—not merely the nearest
file on disk—with `cog config valid-topics`.

### Claude Code integration

The repository includes a drop-in Claude Code layer under
`integrations/claude-code/`: project skills for planning and executing Cog graphs,
plus a `CLAUDE.md` fragment with the standing lifecycle rules. Install the skills
in another project with:

```sh
mkdir -p .claude/skills
cp -R /path/to/cog/integrations/claude-code/.claude/skills/cog-plan .claude/skills/
cp -R /path/to/cog/integrations/claude-code/.claude/skills/cog-execute .claude/skills/
```

If the target project has no `CLAUDE.md`, copy the supplied one to its root. If it
already has one, merge in the `# Cog orchestration` section so existing project
instructions remain intact. Then use:

```text
/cog-plan implement the approved authentication spec
/cog-execute <graph-id>
```

Claude Code discovers project skills from `.claude/skills/<name>/SKILL.md`; see
the [Claude Code skills documentation](https://code.claude.com/docs/en/skills).
The integration assumes `cog` is on `PATH` and a reachable `cogd` is configured
as described above.

---

## Output & exit-code conventions (read this before scripting)

- **stdout is JSON** on success — one object or array per command.
- `--field <name>` / `-r <name>` prints just that top-level field, **raw** (no
  quotes). This is how you capture ids: `G=$(cog graph create plan -r id)`.
- **stderr** carries the error envelope `{"error":{"code":"…","message":"…"}}`.
- **Exit codes:** `0` success · `1` error · `3` `claim-next` found no ready node
  (empty, not an error — lets you branch in a loop).
- `graph render` and `graph watch` print **raw text**, not JSON (pipe them).

**JSON input** — any `--content` / `--output` / `--data` / `--omega` / `import`
value accepts: an inline JSON string, `@path/to/file.json`, or `-` to read stdin.

---

## Command reference

Global flags (any command): `--server`/`COG_ADDR`, `--actor`/`COG_ACTOR`,
`--field`/`-r`.

### events

| Command | Purpose |
|---|---|
| `cog events [--since <cursor>] [--limit <n>] [--kind <k>…] [--entity-kind <k>…] [--topic <path-or-address>] [--address <agent>] [--follow]` | Recall the installation mutation journal as `{cursor,events}` or replay/follow it as one JSON event per SSE frame. `--topic` recursively matches a path or exactly matches an address. Resume with the last `event_id`. |

For race-free UI startup, first capture `cog events --limit 0 -r cursor`, fetch
the initial Home/Topic/Agent views, then run `cog events --since "$cursor"
--follow`. Every event invalidates Home; `graph_id`, `address_id`, and
`topic_addresses` identify narrower views to re-read.

### graph

| Command | Purpose |
|---|---|
| `cog graph create <name> [--description <s>] [--omega <json>] [--topic <path::key>…]` | Create a graph with optional atomic Topic bindings; returns `{id, omega, …}`. Capture both. |
| `cog graph edit <id> [--name <s>] [--description <s>]` | Rename / re-describe. |
| `cog graph get <id>` | Base facts of a graph. |
| `cog graph list [--prototypes]` | All graphs (or only prototypes). |
| `cog graph status <id>` | Derived state: `open` / `ready_set_zero` / `complete`, islands, sealed. |
| `cog graph ready <id>` | The ready node ids — the frontier to dispatch. |
| `cog graph islands <id>` | Island node ids (never ready until wired). |
| `cog graph nodes <id> [--include-tombstoned]` | List nodes. |
| `cog graph edges <id>` | List edges. |
| `cog graph log <id> [--since <seq>] [--limit <n>] [--kind <k>…] [--follow]` | Append-only log / event feed. `--since` returns entries after a seq; `--limit` caps (oldest first); `--kind` (repeatable) filters by kind; `--follow` streams new entries live (SSE) until interrupted. |
| `cog graph add-note <id> --topic <t> --data <json>` | Attach a note directly to the graph; returns its `LogEntry`. |
| `cog graph read-notes <id> [--topic <t>]` | The graph's own notes as `[LogEntry]`, optionally filtered. |
| `cog graph read-node-notes <id> [--topic <t>]` | Node-owned notes as `[{node, name, notes}]`, grouped by node. |
| `cog graph render <id> [--mermaid] [--frontiers]` | Draw the named graph. Default: named ascii tree with frontier tags. `--frontiers`: named header plus one wave per row. `--mermaid`: named enclosing flowchart. Raw text. |
| `cog graph import <spec>` | Create a whole graph (nodes + edges) in one call from JSON. |
| `cog graph seal <id>` / `cog graph unseal <id>` | Lock / unlock all mutation. |
| `cog graph prototype <id>` / `cog graph unprototype <id>` | Set / clear the prototype mark. |
| `cog graph clone <source> <target>` | Copy a prototype's non-omega nodes + edges into a target graph. |
| `cog graph reclaim-stale <graph>` | Reclaim expired claimed nodes (dead workers) to open. |
| `cog graph watch <id>` | Stream graph events (SSE) until interrupted. Raw, long-lived. |

### node

| Command | Purpose |
|---|---|
| `cog node add <graph> --name <s> --content <json>` | Add a node; returns its `id`. |
| `cog node edit <id> --content <json>` | Replace content. |
| `cog node remove <id>` | Tombstone a node (blocked while claimed). |
| `cog node get <id>` | The node (status, output, lease, …). |
| `cog node claim <id>` | Exclusively claim a specific node. |
| `cog node claim-next <graph> [--wait <secs>] [--with-inputs]` | Claim any ready node. `--wait` long-polls; `--with-inputs` bundles `{node, inputs}`. Exit `3` if none ready. |
| `cog node heartbeat <id>` | Extend the lease on a claimed node. |
| `cog node release <id>` | Give a claimed node back to open. |
| `cog node reopen <id>` | Reopen a closed node. |
| `cog node close <id> --resolution <done\|failed\|abandoned> [--output <json>]` | Close a node, optionally attaching its result. |
| `cog node inputs <id>` | Predecessors' outputs — this node's inputs. |
| `cog node log <id> [--since <seq>] [--limit <n>] [--kind <k>…] [--follow]` | The node's append-only log / event feed. Same filters and `--follow` as `graph log`. |
| `cog node add-note <id> --topic <t> --data <json>` | Attach an operator note; returns its `LogEntry`. |
| `cog node read-notes <id> [--topic <t>]` | The node's notes as `[LogEntry]`, optionally filtered. |

### edge

| Command | Purpose |
|---|---|
| `cog edge add <graph> <from> <to>` | Add a dependency `from → to`. |
| `cog edge remove <graph> <from> <to>` | Remove it. |

### address

| Command | Purpose |
|---|---|
| `cog address register --name <s> --provider <codex\|claude> --session <id> --cwd <path>` | Durably bind an address to one provider session. |
| `cog address list` / `cog address get <id>` | Discover addresses and immutable binding metadata. |
| `cog address retire <id>` | Terminally retire an address and its runtime route. |
| `cog address delivery-status <id>` | Inspect `ready`/`coalescing`/`in_flight`/retry/block state, window, active attempt, presence, and cursor. |
| `cog address retry-delivery <id>` | Clear a delivery block/retry delay without moving the cursor. |
| `cog address skip-delivery <id> <event-id>` | Audit and advance past one blocked event. |

### mail, topic, chat, and object

| Command | Purpose |
|---|---|
| `cog mail create --name <s> --from <address> [--to <address>…] --content <json> [--ref <kind:id>…] [--topic <path::key>…]` | Create Mail and its first immutable entry; no `--to` creates a Bulletin. Only Bulletins may receive Topic bindings. |
| `cog mail add-entry <mail> --from <address> --content <json> [--ref <kind:id>…]` | Append as an existing participant. |
| `cog mail get <id>` / `cog mail list` | Read globally visible Mail; references expand one level. |
| `cog mail inbox <address> [--since <event-id>] [--limit <n>]` | Fetch addressed entries in global event order. |
| `cog mail bulletins [--since <event-id>] [--limit <n>]` | Fetch system-wide zero-recipient Mail; never a push subscription. |
| `cog bulletin create <path::key> --from <address> --content <json> [--name <s>] [--ref <kind:locator>…]` | Create a fetch-only Bulletin at an exact Topic Address; Name defaults to the leaf key. |
| `cog bulletin get <locator>` | Read one Bulletin by Object ID or Topic Address. |
| `cog bulletin add-entry <locator> --from <address> --content <json> [--ref <kind:locator>…]` | Append an immutable update through the dedicated Bulletin noun. |
| `cog topic resolve <path::key>` / `cog topic list <path> [--kind <kind>]` | Resolve one exact address or recursively discover paginated live bindings; pass `""` as the path to list from the derived root. |
| `cog topic bind <path::key> --graph <id>` | Bind an address immutably; `--bulletin` and `--chat` select the other V1 target kinds. |
| `cog topic remove <path::key>` | Tombstone a binding permanently; its historical target remains resolvable and the address is never reused. |
| `cog chat create <path::key> --from <address> [--name <s>] [--address <alias>…]` | Create a Chat at one or more addresses and auto-join its creator; Name defaults to the first address's leaf key. |
| `cog chat join <locator> --address <address>` / `leave` | Start future-only delivery or stop delivery/sending; history remains replayable. |
| `cog chat send <locator> --from <address> --content <json> [--ref <kind:locator>…]` | Append as a current member and broker-deliver to every other member. |
| `cog chat get <locator>` / `members` / `history` | Read the complete object, current members, or replayable history. |
| `cog object get <kind> <id>` | Resolve a supported typed Cog object as `live`, `tombstoned`, `missing`, or `unsupported`. |

### admin

| Command | Purpose |
|---|---|
| `cog admin checkpoint` | Fold the WAL into the database (durability). |

### config

| Command | Purpose |
|---|---|
| `cog config valid-topics` | Show the running server's effective note-topic policy as `{restricted, valid_topics}`. |

---

## Workflows

Claude Code agents making non-trivial feature or process changes must follow the
canonical self-hosting policy in [`CLAUDE.md`](CLAUDE.md): create and show a Cog
graph before tracked-file edits, execute by claiming and closing its nodes, and
record final evidence in a worklog. `AGENTS.md` is a compatibility bridge for
other agent hosts. Validate the evidence with:

```sh
scripts/check-cog-worklog.sh docs/worklog/<feature>.md
```

### 1. Build a plan graph

Decompose work into nodes, wire dependencies, converge on omega. Every terminal
node must point at omega, or it is a silent island.

```sh
G=$(cog graph create "build-feature" --description "ship X" -r id)
OM=$(cog graph get "$G" -r omega)

A=$(cog node add "$G" --name compile --content '{"cmd":"cargo build"}' -r id)
B=$(cog node add "$G" --name test    --content '{"cmd":"cargo test"}'  -r id)

cog edge add "$G" "$A" "$B"     # test depends on compile
cog edge add "$G" "$B" "$OM"    # test is terminal → omega

cog graph render "$G"           # eyeball it (omega ends bottom-right)
cog graph render "$G" --frontiers   # see the parallel waves
```

Or create everything in one call with `graph import` (inline JSON / `@file` / `-`).

### 2. Drive the graph as a work queue

`claim-next --wait` turns cog into a blocking dispatch primitive. Loop until the
graph is complete.

```sh
while :; do
  node=$(cog node claim-next "$G" --wait 30 --with-inputs); code=$?
  [ $code -eq 3 ] && break                 # nothing ready → done (or all in flight)
  [ $code -ne 0 ] && { echo "error"; break; }

  id=$(printf '%s' "$node" | jq -r '.node.id')
  # … do the work, reading .inputs for predecessors' outputs …

  cog node close "$id" --resolution done --output '{"ok":true}'
done
```

For long tasks, `cog node heartbeat "$id"` before the lease expires; if a worker
dies, `cog graph reclaim-stale "$G"` returns its node to the frontier.

### 3. Pass results down the edges

A node attaches an **output** at close; successors read it as **inputs**.

```sh
cog node close "$build" --resolution done --output '{"artifact":"target/app"}'
# later, in a successor:
cog node inputs "$test"          # [{node, name, output}, …]
# or claim + inputs in one round-trip:
cog node claim-next "$G" --with-inputs
```

### 4. Record deviations and progress with notes

Notes are the durable record of how reality diverged from the plan. Choose a
topic allowed by `.cog.config`; filter on it later. This repository permits
`decision`, `progress`, `deviation`, `blocker`, `authorization`, `finding`,
`verification`, `review`, and `deployment`. Put finer distinctions in the JSON
data instead of inventing another topic. Ownership says what the note is about:
use a graph note for context shared by the whole body of work, and a node note
for context specific to one unit.

```sh
cog node add-note "$id" --topic deviation --data '{"why":"api changed, added retry"}'
cog node add-note "$id" --topic progress  --data '{"pct":50}'
cog graph add-note "$G" --topic decision --data '{"why":"applies to the whole graph"}'

cog node read-notes "$id" --topic deviation
cog graph read-notes "$G" --topic decision       # notes about the graph itself
cog graph read-node-notes "$G" --topic deviation # every node's deviations, grouped
```

Each add returns the appended `{seq, at, actor, kind:"note", topic, data}` entry.
The same entry appears in its owner's full `graph log` or `node log`, interleaved
with system events in authoritative `seq` order. `read-notes` is owner-local and
note-only; `graph read-node-notes` is the separate cross-node aggregation.

Notes are immutable history: there is no edit, delete, or move. Graph notes may be
added to open or complete graphs and prototypes; node notes may be added while the
node is open, claimed, or closed. Both require opaque JSON `--data` (use `{}` for
an empty payload), and both respect the seal. Graph-note history is specific to
that graph and is not copied by `graph clone` or `graph import`.

Note Topics are exact, case-sensitive labels: non-empty, at most 64 characters, with
no newline, and—when configured—members of `notes.valid-topics`. Enforcement
only affects new writes; historical notes with older topics remain readable and
filterable. Compatibility: `graph read-notes` now means notes owned by the graph
itself. Code that used its former grouped-node response must use
`graph read-node-notes`.

### 5. Exchange durable agent mail

Address registration is a control-plane step for a real provider session. The
embedded broker is lazy: with no pending addressed Mail or joined-Chat entries,
it does not probe, launch, resume, mark present, or give the model a turn. The
first pending entry opens a 30-second quiet window with a 60-second hard cap;
every fitting entry across all direct Mail and joined Chats is delivered in one
event-ordered wake. Codex uses App Server to steer an active turn or start an
idle one; Claude uses a broker-owned resumable `stream-json` CLI process. The
durable cursors advance only after that provider turn completes successfully.
A crash at the completion/commit boundary can redeliver an event, so consumers
should use the stable `event_id` as deduplication context.

```sh
ALICE=$(cog address register --name alice --provider codex \
  --session "$CODEX_THREAD_ID" --cwd "$PWD" -r id)
BOB=$(cog address register --name bob --provider claude \
  --session "$CLAUDE_SESSION_ID" --cwd "$PWD" -r id)

MAIL=$(cog mail create --name review --from "$ALICE" --to "$BOB" \
  --content '{"request":"review the storage migration"}' \
  --ref "graph:$G" -r id)
cog mail add-entry "$MAIL" --from "$BOB" --content '{"status":"reviewed"}'

# A system-wide note is fetched, never broadcast. Its Topic Address is assigned
# atomically with creation and can be used for later reads and updates.
cog bulletin create project23::release-freeze --from "$ALICE" \
  --content '{"notice":"freeze at 17:00"}'
cog bulletin get project23::release-freeze
cog mail bulletins --since 0
```

Mail is globally readable local communication, not authentication or secrecy.
Only participants may append, but addressing controls broker delivery rather
than read authorization. References are informational and never make a Node
ready or represent work.

Hierarchical Topics are a separate addressing layer from Note Topics. A Topic
Address such as `project23/migrations::plan` can replace a compatible object ID;
one object can have several addresses without changing its identity. Bindings are
immutable and never reused. Chats use the same global communication event
order as direct Mail, but each active membership owns its own future-only
delivery cursor:

```sh
cog topic bind project23/migrations::plan --graph "$G"
CHAT=$(cog chat create project23::migration-team --name migrations \
  --from "$ALICE" -r id)
cog chat join "$CHAT" --address "$BOB"
cog chat send project23::migration-team --from "$ALICE" \
  --content '{"status":"migration ready"}' \
  --ref graph:project23/migrations::plan
cog chat history "$CHAT" --since 0
```

Every Mail/Chat mutation signals the same broker wakeup. The broker first checks
durable pending state for each affected address; a wake with nothing pending is
only a database check and never invokes Codex or Claude. Bulletins remain
fetch-only and are never included.

### 6. Observe

```sh
cog graph status "$G"                 # complete? ready-set-zero? sealed?
cog graph ready "$G"                  # what can run now
cog graph render "$G" --frontiers     # named header, then the wave structure
cog graph watch "$G"                  # live {status,ready} state view (SSE), until Ctrl-C
cog graph log "$G" --follow           # live event feed: replays the log, then tails new entries
cog graph log "$G" --since 12 --kind status_changed   # recall: transitions after seq 12
```

`graph watch` streams the current *state* (`{status, ready}`); `graph log
--follow` streams the *events* themselves from the append-only log, each tagged
with its `seq`, and reconnects without gaps via `Last-Event-ID`.

### 7. Reuse a workflow with prototypes

```sh
cog graph prototype "$G"              # mark reusable
NEW=$(cog graph create "run-2" -r id)
cog graph clone "$G" "$NEW"           # copy its non-omega nodes + edges to wire up
```

---

## Idioms & gotchas

- **Capture ids with `-r`** (`-r id`, `-r omega`) — never parse the whole JSON when
  you want one field.
- **Wire terminals to omega.** A node with no path to omega is an *island*: it never
  becomes ready. `cog graph islands <id>` finds them.
- **`claim-next` exit `3` is normal** — it means the frontier is momentarily empty
  (all workable nodes claimed, or the graph is done). Branch on it, don't treat it
  as failure.
- **Sealing blocks everything**, including `add-note`. Unseal to mutate.
- **A note is a log entry** — it also appears in its owner's `node log` or
  `graph log`; `read-notes` is the owner-local, note-only view, while
  `graph read-node-notes` is the grouped cross-node view.
- **Mail is not a graph queue** — only Nodes represent work or affect readiness.
  Mail references can point at graph objects but carry no dependency semantics.
- **Bulletins are fetch-only** — use `cog mail bulletins`; registering a new
  address never replays or pushes bulletin history.
- **Topics address objects; Note Topics classify notes** — hierarchical Topic
  components are lowercase URL-safe keys, while `notes.valid-topics` controls the
  existing case-sensitive Note Topic labels.
- **Chat memberships start now** — joining does not enqueue old entries. Use
  `chat history` for explicit replay.
- **Delivery is at least once** — the address cursor advances after provider
  transport acceptance, not after a model acknowledgement. Stable event ids make
  duplicates recognizable.
- **Topic policy is startup configuration** — ask the operator to restart `cogd`
  after changing `notes.valid-topics`; existing note history is never rejected on read. Use
  `cog config valid-topics` to confirm what the running server loaded.
- **Durability** — `cogd` checkpoints on SIGTERM. Do not delete a live db's `-wal` /
  `-shm` sidecars. Force a checkpoint with `cog admin checkpoint`.
- **Frontiers are a planning layering**, not the runtime schedule — a node is
  claimable the moment its own predecessors close, not when its whole wave finishes.
```
