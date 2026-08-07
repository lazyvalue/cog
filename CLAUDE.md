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
  ([spec-cli](docs/specs/spec-cli.md)). Run `cogd`, then `cog <noun> <verb>`.
- Client output is JSON on stdout. Input via args, sometimes JSON (files, stdin).

## Workflow (docs & specs)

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

## Build

- `cargo check` / `cargo test` from the repo root.
- Run: `cargo run -p cog-cli -- hash-id "some task"`.
