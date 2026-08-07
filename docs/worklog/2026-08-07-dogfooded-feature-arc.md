# Worklog: dogfooded feature arc

**Date:** 2026-08-07
**Branches touched:** main

Continues the 2026-08-06 graph/storage/client-server worklogs. This session built a
run of features, each via the full loop: `/spec` (interview) → `/plan` (decompose
into a cog graph) → `/implement` (a subagent per ready node, driven off `cog graph
ready` / `claim-next`). **cog is now self-hosting** — it orchestrates the building
of its own features.

## Built (with status)

- **Prototypes** — `spec-prototypes` ACTIVE. A prototype is a graph with a marker;
  reuse = `clone` its non-omega nodes + edges into a target (ADR-0007). First
  feature built by dogfooding; ran both design reviewers (first use of the wired
  step).
- **Render** — `spec-render` ACTIVE. `cog graph render [--mermaid]`; the ascii mode
  is a `cargo tree`-style dependency-tree drawing (built by hand — needs visual
  iteration).
- **Ergonomics** — `spec-ergonomics` ACTIVE. Mandatory node **names** (shown in
  render), **`claim-next`** dispatch primitive (+ **`--wait`** long-poll via
  `tokio::Notify`), **`--field`** extraction, one-call **import**. Closed the four
  gaps found while dogfooding.
- **Ops** — `spec-ops` ACTIVE. **Leases** (60s TTL, `heartbeat`, reclaim of dead
  workers), **durable shutdown** (SIGTERM checkpoint + `admin checkpoint`),
  **`graph watch`** (SSE on the `Notify`).
- **Node I/O** — `spec-io` ACTIVE. `close --output`, `node inputs`, opt-in
  `claim-next --with-inputs` bundle (pull model; bare-node default preserved).

Whole workspace: `cargo test` green (**136 tests**), 0 warnings. Five crates:
`cog-core`, `cog-store`, `cog-server` (`cogd`), `cog-cli` (`cog`). Migrations 0001–
0005.

## Decisions

- ADR-0007 — prototypes are clonable graphs, not a templated entity.
- Node-output shape = **option 3**: output is a node field set at close; `node
  inputs` is the read; `claim-next --with-inputs` is an opt-in bundle so the
  default claim shape (a bare node) never breaks.
- claim-next dispatch uses **long-poll** (`--wait`), not SSE; SSE is `graph watch`
  (observability). Exclusive claim stays the CAS; SSE broadcasts.

## Verification status

- **Verified end to end** (live cogd ↔ cog): clone→islands, render (both modes),
  the four ergonomics features, `claim-next --wait` wake latency (~1s, not the
  timeout), leases/heartbeat, `graph watch` stream, checkpoint truncation, **data
  surviving SIGTERM + WAL deletion** (the r2z-loss scenario, now fixed), and a
  build→test **output handoff** via `--with-inputs`.
- **Assumed / not verified:** true multi-*process* concurrency (still thread-tested);
  reviewers were run only on `spec-prototypes` — the rest had inline self-review.
- **Lost:** graph `r2z` (the original prototype-plan run) — deleted its WAL sidecar
  after an abrupt `cogd` kill. The durable-shutdown feature fixes this; don't delete
  a live WAL db's `-wal`/`-shm`.

## Next

- **Topics on updates** (READY, next) — `node update --topic` + `graph updates
  --topic`, grouped by node; subsumes a deviation view and log filtering.
- Then: address-nodes-by-name, a `cog status`/ping, id prefix, a real multi-process
  test. See `docs/backlog.md`.
