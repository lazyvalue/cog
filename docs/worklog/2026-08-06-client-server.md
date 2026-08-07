# Worklog: client/server

**Date:** 2026-08-06
**Branches touched:** main (e8c713a)

Continues the same-day graph-and-storage worklog. This session designed and built
the client/server layer and hardened the tooling.

## Built (with status)

- **Architecture pivot** — cog is a client/server system: `cogd` owns `cog-store`
  behind a loopback HTTP API, `cog` is a thin client (ADR-0006). Surfaced mid-CLI
  interview and re-mapped.
- **Specs** — `spec-server` and `spec-cli`, both `ACTIVE` (19f2a05, d05a375,
  f6de959). `spec-storage` revised for the discovery reads.
- **`cog-store`** — `list_graphs` / `list_nodes` discovery reads (96e2946);
  `edit_graph` made partial (Option fields, COALESCE) during review.
- **`cogd`** (`cog-server`, f6de959) — axum RPC-over-HTTP under `/v1`,
  `Arc<Mutex<Store>>`, `X-Cog-Actor` required on mutations, error envelope +
  code→status map, db resolution, `/v1/health`. Built by a sub-agent. 7 HTTP
  integration tests.
- **`cog`** (`cog-cli`, f6de959) — clap noun-verb tree, nearest `.cog.config`
  (KDL), locator/actor resolution, reqwest calls, JSON input, error/exit
  convention. Built by a sub-agent. 18 tests.
- **`/spec` reviewers wired in** (e8c713a) — the adversarial + architecture
  reviewers now run after a spec is written.

Whole workspace: `cargo test` green (59 tests), 0 warnings.

## Open / unresolved

- Within-spec nits left unfixed (backlog): collection reads return `200 []` for an
  unknown graph (only GET-by-id 404s); scheme-less `COG_ADDR` degrades to
  "no server"; actor falls back to `"unknown"` if `$USER` unset.
- The four specs predate the wired reviewers — never adversarially reviewed.

## Decisions

- ADR-0006 — cog is a client/server system over HTTP (`cogd` + `cog`, loopback,
  port 7666).

## Verification status

- **Verified:** 59 tests across five crates. A **live end-to-end** (spawned `cogd`,
  drove it with the `cog` binary over HTTP) confirmed the readiness flow, graph
  status, node status, the graph log, the conflict error envelope (exit 1), and
  the unreachable-server message.
- **Assumed / not verified:** concurrent multi-*process* clients against one
  `cogd` (single mutex reasoned correct, not load-tested); the panic→500 path
  (added, not triggered in a test).

## Next

- Spec prototypes — parameterized, repeatable definitions that instantiate into
  graphs; the layer where "deviation from the plan" is compared.
