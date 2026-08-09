# cog

Agent work orchestration. A server (`cogd`) plus a client (`cog`) for running work
through parameterized, mutable **graphs** of tasks, with a durable record of how
execution deviates from the plan.

This README is written for **agents** wiring cog into skills and workflows. It is a
command reference and a set of copy-paste workflows. For design detail see
`docs/specs/`; for the vocabulary see `DOMAIN.md`.

---

## Mental model

- **Graph** — one body of work: a directed acyclic set of **nodes** joined by
  **edges**. Every graph has a single **omega** node (the sink) it completes by
  closing.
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
  **topic** and carrying opaque JSON. The curated channel for deviations and
  progress.
- **Lease** — the expiry on a claim. A claimed node whose lease passes without a
  heartbeat is reclaimed to open, so a dead worker never holds a node forever.
- **Sealed / Prototype** — operator flags on a graph: *sealed* rejects all mutation;
  a *prototype* can be cloned to seed new graphs.

---

## Setup

```sh
# 1. Start the server (owns the SQLite store; binds 127.0.0.1:7666).
cogd --db ./cog.db            # SIGTERM checkpoints and exits cleanly

# 2. Point the client at it (any one of):
export COG_ADDR=http://127.0.0.1:7666      # env
cog --server http://127.0.0.1:7666 …       # flag
# or a .cog.config discovered upward from the cwd (KDL):
#   client {
#       url "http://127.0.0.1:7666"
#       actor "my-agent"
#   }

# 3. Check it is up.
curl -s $COG_ADDR/v1/health                # {"status":"ok",...}
```

**Actor.** Mutations are attributed to an **actor** — set `--actor <id>` or
`COG_ACTOR`, else it defaults to the OS user. Use a stable agent id so the log and
notes say who did what.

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

### graph

| Command | Purpose |
|---|---|
| `cog graph create <name> [--description <s>] [--omega <json>]` | Create a graph; returns `{id, omega, …}`. Capture both. |
| `cog graph edit <id> [--name <s>] [--description <s>]` | Rename / re-describe. |
| `cog graph get <id>` | Base facts of a graph. |
| `cog graph list [--prototypes]` | All graphs (or only prototypes). |
| `cog graph status <id>` | Derived state: `open` / `ready_set_zero` / `complete`, islands, sealed. |
| `cog graph ready <id>` | The ready node ids — the frontier to dispatch. |
| `cog graph islands <id>` | Island node ids (never ready until wired). |
| `cog graph nodes <id> [--include-tombstoned]` | List nodes. |
| `cog graph edges <id>` | List edges. |
| `cog graph log <id>` | Full append-only log (system events + notes). |
| `cog graph add-note <id> --topic <t> --data <json>` | Attach a note directly to the graph; returns its `LogEntry`. |
| `cog graph read-notes <id> [--topic <t>]` | The graph's own notes as `[LogEntry]`, optionally filtered. |
| `cog graph read-node-notes <id> [--topic <t>]` | Node-owned notes as `[{node, name, notes}]`, grouped by node. |
| `cog graph render <id> [--mermaid] [--frontiers]` | Draw the graph. Default: ascii tree with frontier tags. `--frontiers`: one wave per row. `--mermaid`: flowchart. Raw text. |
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
| `cog node log <id>` | The node's append-only log. |
| `cog node add-note <id> --topic <t> --data <json>` | Attach an operator note; returns its `LogEntry`. |
| `cog node read-notes <id> [--topic <t>]` | The node's notes as `[LogEntry]`, optionally filtered. |

### edge

| Command | Purpose |
|---|---|
| `cog edge add <graph> <from> <to>` | Add a dependency `from → to`. |
| `cog edge remove <graph> <from> <to>` | Remove it. |

### admin

| Command | Purpose |
|---|---|
| `cog admin checkpoint` | Fold the WAL into the database (durability). |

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

Notes are the durable record of how reality diverged from the plan. Pick your own
topics; filter on them later. Ownership says what the note is about: use a graph
note for context shared by the whole body of work, and a node note for context
specific to one unit.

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

Topics are opaque, non-empty labels of at most 64 characters with no newline.
Compatibility: `graph read-notes` now means notes owned by the graph itself. Code
that used its former grouped-node response must use `graph read-node-notes`.

### 5. Observe

```sh
cog graph status "$G"                 # complete? ready-set-zero? sealed?
cog graph ready "$G"                  # what can run now
cog graph render "$G" --frontiers     # the wave structure
cog graph watch "$G"                  # live event stream (SSE), until Ctrl-C
```

### 6. Reuse a workflow with prototypes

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
- **Durability** — `cogd` checkpoints on SIGTERM. Do not delete a live db's `-wal` /
  `-shm` sidecars. Force a checkpoint with `cog admin checkpoint`.
- **Frontiers are a planning layering**, not the runtime schedule — a node is
  claimable the moment its own predecessors close, not when its whole wave finishes.
```
