# Worklog: cog-connection-diagnostics

**Date:** 2026-08-12
**Branches touched:** main (uncommitted) — report actionable cogd connection failures

## Cog execution evidence

- Graph id: `w0c`

### Initial render

```text
graph diagnose-cog-connection-failures (frontiers)
frontier 0: connection-diagnostics [open]
frontier 1: quality-worklog [open]
frontier 2: omega [open] (omega)
```

### Node execution

- `92w` `connection-diagnostics`: claimed → closed; output: `{"summary":"Added source-chain connection diagnostics and sandbox permission guidance for ordinary and watch requests; documented behavior and verified EPERM output.","tests":["cargo test -p cog-cli connection_failure_includes_cause_and_permission_hint","target/debug/cog graph list (sandbox EPERM diagnostic)","target/debug/cog graph watch w0c (sandbox EPERM diagnostic)"]}`
- `erm` `quality-worklog`: claimed → closed; output: `{"summary":"Workspace tests and checks pass; required worklog validates. Full clippy remains blocked by pre-existing lints outside this change."}`
- `n3i` `omega`: claimed → closed; output: `{"summary":"Connection diagnostics graph completed."}`

### Notes

- Graph, seq `3`, topic `deviation`: host `cogd` is healthy at `127.0.0.1:7666`, but sandboxed processes receive `EPERM` on loopback; graph operations therefore required scoped host authorization.

### Final status

- Status: `complete`

```text
graph diagnose-cog-connection-failures (frontiers)
frontier 0: connection-diagnostics [done]
frontier 1: quality-worklog [done]
frontier 2: omega [done] (omega)
```

## Built (with status)

- `cog` now preserves the complete HTTP transport source chain for connection failures and prints a loopback/network-permission hint for sandboxed agents.
- Ordinary requests and `graph watch` use the same tested diagnostic formatter.
- `docs/specs/spec-cli.md` specifies the actionable failure output.
- `cargo check --workspace` and `cargo test --workspace` pass.

## Open / unresolved

- `cargo clippy --workspace --all-targets -- -D warnings` remains red on pre-existing `should_implement_trait` lints in `cog-core` and a pre-existing `collapsible_if` lint in `cog-cli`.
- `cargo fmt -p cog-cli -- --check` reports existing formatting drift throughout `crates/cog-cli/src/lib.rs`; the new code itself passes `git diff --check`.

## Decisions

- None. The diagnostic change refines the existing CLI error contract without changing the client/server architecture.

## Verification status

- Verified unit behavior, both live sandbox failure paths, workspace compilation, and the complete workspace test suite.
- `scripts/check-cog-worklog.sh docs/worklog/2026-08-12-cog-connection-diagnostics.md` passes.

## Next

- Configure an exact `127.0.0.1` network allow rule or a persistent `cog` command rule for agent sessions that should reach the host service automatically.
