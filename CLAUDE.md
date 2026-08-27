# Cog

Agent work orchestration and communication. A server + CLI for running agents
through parameterized, repeatable, mutable workflows, with durable record-keeping
of how execution deviates from the plan.

## First principle

**Minimal.** Every feature must earn its place by solving a stated core problem.
Challenge scope that does not. See the project brief for the problem list.

## Domain model

The ubiquitous language lives in [DOMAIN.md](DOMAIN.md) — read it before
designing. In brief: a **Graph** is a directed acyclic set of related **Nodes**
(units of work) joined by directional **Edges**; a node is *reachable* when every
node pointing to it is closed; each graph has a single terminal node.

The graph substrate is specified in
[docs/specs/spec-graph.md](docs/specs/spec-graph.md) (ACTIVE) and implemented in
`cog-core` + `cog-store`.

## Stack

- Rust workspace: `cog-core` (types + id derivation), `cog-store` (SQLite
  persistence + SQL-view derivation, [spec-storage](docs/specs/spec-storage.md)),
  `cog-server` (`cogd` binary), `cog-cli` (`cog` client binary). All specs ACTIVE.
- Client/server ([ADR-0006](docs/decisions/0006-client-server-over-http.md)):
  `cogd` owns `cog-store` behind a loopback HTTP API on port 7666
  ([spec-server](docs/specs/spec-server.md)); `cog` is the client
  ([spec-cli](docs/specs/spec-cli.md)). Repository agents use the existing
  operator-owned `cogd` at `http://127.0.0.1:7666`; they do not manage its
  lifecycle.
- Client output is JSON on stdout. Input via args, sometimes JSON (files, stdin).

## Workflow (docs & specs)

### Mandatory Cog self-hosting (canonical policy)

This section is the canonical agent policy for this Claude Code repository. It
applies to every request to specify, plan, implement, or otherwise make a
non-trivial product or process change. The user's request authorizes creation of
the planning graph; do not require a second approval unless the scope itself is
ambiguous.

Routine operations and small, localized changes whose implementation and
verification are obvious do not require a Cog graph. Do not create a graph
solely because a request touches tracked files; use one when the work genuinely
benefits from decomposition and durable orchestration evidence.

1. **Preflight before edits.** Before editing any tracked file, confirm the
   existing `cogd` at `http://127.0.0.1:7666` is reachable and create or import
   a Cog graph for the work. Use actor `claude-code` for mutations. An initial
   connection failure is presumed to be a sandbox or loopback-permission issue:
   request narrowly scoped authorization and retry before declaring Cog
   unavailable. **Agents must never start, stop, restart, signal, or otherwise
   manage `cogd`.**
2. **Show the plan.** Report the graph id and
   `cog graph render <id> --frontiers` output to the user before implementation.
3. **Model real execution.** Nodes are independently verifiable units; edges are
   actual prerequisites; every terminal work node must lead to omega.
4. **Execute through Cog.** Claim a ready node before starting its unit, keep
   long claims alive with heartbeats, and close it only after verification with
   meaningful JSON output. Release work that cannot continue.
5. **Keep Cog authoritative.** Re-read status, ready nodes, inputs, logs, and notes
   rather than relying on conversation memory. Update the graph before doing
   newly discovered work.
6. **Record reality.** Put cross-cutting decisions and deviations on the graph;
   use node notes when they concern one unit only. Never silently diverge from
   the graph.
7. **Prove completion.** An empty ready set is not completion. Claim and close
   omega, confirm `cog graph status <id>` is `complete`, and capture the final
   frontier render.
8. **Leave evidence.** Create or update a worklog from
   `docs/worklog/template.md`, run
   `scripts/check-cog-worklog.sh <worklog>`, and include the graph id, final
   status, and final render in the handoff.

Claude's TodoWrite, task lists, prose plans, or any host plan tool may supplement
Cog but must never replace it. If Cog remains unavailable after an authorized
connection retry, or the graph cannot be created, stop before editing tracked
files and surface the prerequisite; do not attempt to make Cog available by
managing `cogd`. Do not fabricate progress or reconstruct a graph after
implementation. The user may explicitly opt out for a particular request.

- `/spec` — a round-based interview that drives every open decision to a settled
  answer, sharpens `DOMAIN.md` and records ADRs inline, and writes the spec under
  `docs/specs/`.
- `/plan` — decompose a spec into a **cog graph** of tasks (nodes = units, edges =
  dependencies) so the parallelizable frontier is explicit. Dogfoods cog.
- `/implement` — build an approved spec, or **drive a cog graph** from `/plan`
  (claim ready nodes, spawn a subagent each, close them): the build/check/
  `/code-review` loop, tests at the seams, spec status kept current, deviations
  noted.
- `/worklog` — checkpoint a session under `docs/worklog/`; update `docs/backlog.md`.

`DOMAIN.md` is the glossary; `docs/decisions/` holds ADRs (light format —
`docs/decisions/0000-template.md`); `docs/backlog.md` holds open work. Read the
backlog before starting.

Reusable Claude Code integration assets for other projects live under
`integrations/claude-code/`: `/cog-plan`, `/cog-execute`, and a mergeable
`CLAUDE.md` fragment. Keep those generic; project-specific methodology stays in
this repository's `.claude/skills/`.

## Build & run

- `cargo check` / `cargo test` from the repo root.
- The server is operator-owned infrastructure already running at
  `http://127.0.0.1:7666`. Agents must never launch `cogd` or manage that
  process. Point the client at the existing server with `COG_ADDR` or a
  `.cog.config`, then: `cog graph create …`, `cog node claim-next <g> --wait 30`,
  `cog graph render <g>`, etc.
- cog is **self-hosting**: build features by `/plan`-ing a spec into a cog graph
  and `/implement`-ing it — a subagent per ready node, driven off `cog graph ready`
  / `cog node claim-next`, closing nodes as they land. See the recent worklogs for
  worked examples.

## Feature specs

`spec-graph`/`spec-storage` (substrate) · `spec-server`/`spec-cli` (client/server) ·
`spec-prototypes` (clone) · `spec-render` · `spec-ergonomics` (names, claim-next
`--wait`, `--field`, import) · `spec-ops` (leases, durable shutdown, watch SSE) ·
`spec-io` (node output/inputs) and `spec-agent-mail` (installation-wide agent
communication and local broker) and `spec-topics` (hierarchical Topic addressing
and Chats) and `spec-events` (installation-wide mutation recall and SSE) are
ACTIVE. ADR-0001…0011 record the load-bearing decisions.
