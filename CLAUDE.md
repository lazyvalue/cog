# Cog

Agent work orchestration and communication. A server + CLI for running agents
through parameterized, repeatable, mutable workflows, with durable record-keeping
of how execution deviates from the plan.

## First principle

**Minimal.** Every feature must earn its place by solving a stated core problem.
Challenge scope that does not. See the project brief for the problem list.

## Domain model

- **Graph** — a directed acyclic set of related tasks (analogous to an epic).
  Has a hash id, name, description, nodes, edges, a derived status, and a single
  terminal node. Mutable.
- **Node** — a unit of work. Has a hash id, `content` (task description or
  arbitrary structured JSON), an append-only `log`, and a `status`
  (`open` / `claimed` / `closed`). A node is *reachable* only when every node
  pointing to it is `closed`.
- **Edge** — directional, `from → to`, untyped for now. Carries no data beyond
  direction.

Provisional types live in `crates/cog-core`. They are **not yet spec-governed** —
run `/spec` before building storage or the CLI surface on them.

## Stack

- Rust workspace (`crates/cog-core`, `crates/cog-cli`; `cog` binary).
- SQLite for storage (not yet scaffolded — deferred until spec'd).
- CLI output is JSON on stdout. Input via CLI args, sometimes JSON (files, stdin).

## Workflow (docs & specs)

- `/spec` — draft or revise a spec under `docs/specs/`, with parallel adversarial
  + architecture reviews.
- `/decision` — record an ADR under `docs/decisions/`.
- `/worklog` — checkpoint a session under `docs/worklog/`; update `docs/backlog.md`.

`docs/backlog.md` holds open work. Read it before starting.

## Build

- `cargo check` / `cargo test` from the repo root.
- Run: `cargo run -p cog-cli -- hash-id "some task"`.
