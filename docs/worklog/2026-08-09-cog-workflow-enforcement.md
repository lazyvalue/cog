# Worklog: mandatory Cog workflow enforcement

**Date:** 2026-08-09
**Branches touched:** current branch

## Cog execution evidence

- Graph id: `ztt`

### Initial render

Shown to the user before tracked-file edits:

```text
graph (frontiers)
frontier 0: Define mandatory agent workflow [open]
frontier 1: Add repository verification [open], Require worklog evidence [open]
frontier 2: Document and verify policy [open]
frontier 3: omega [open] (omega)
```

### Node execution

- `2qf` `Define mandatory agent workflow`: claimed → closed; output: `{"artifact":"AGENTS.md","rules":["graph before edits","claim/close execution","notes for deviations","complete omega before handoff"]}`
- `xwy` `Add repository verification`: claimed → closed; output: `{"artifact":"scripts/check-cog-worklog.sh","verification":"sh -n passed"}`
- `yb4` `Require worklog evidence`: claimed → closed; output: `{"artifact":"docs/worklog/template.md","required_evidence":["graph id","initial render","node outputs","notes","final status"]}`
- `4a7` `Document and verify policy`: claimed → closed; output: `{"artifacts":["CLAUDE.md","README.md"],"verification":{"workspace_tests":"165 passed","diff_check":"clean"}}`
- `1ex` `omega`: claimed → closed; output: `{"outcome":"Mandatory Cog workflow is documented and mechanically checked."}`

### Notes

- Graph, seq `8`, topic `deviation`: the local CLI and server binaries were stale; rebuilt the workspace and gracefully restarted `cogd`.
- Graph, seq `9`, topic `decision`: tracked-file edits require a real graph id and initial render; informal plans cannot substitute; Cog failure is fail-closed.
- Graph, seq `10`, topic `deviation`: sandboxed server tests could not bind loopback ports; the approved-network rerun passed all 165 tests.

### Final status

- Status: `complete`

```text
graph (frontiers)
frontier 0: Define mandatory agent workflow [done]
frontier 1: Add repository verification [done], Require worklog evidence [done]
frontier 2: Document and verify policy [done]
frontier 3: omega [done] (omega)
```

## Built (with status)

- Added a mandatory, fail-closed Cog workflow for non-trivial feature and process
  changes; a follow-up compatibility pass made root `CLAUDE.md` canonical and
  reduced `AGENTS.md` to a bridge for other agent hosts.
- Updated the worklog template with auditable execution evidence.
- Added `scripts/check-cog-worklog.sh` to mechanically validate that evidence.
- Linked the mandatory policy from `README.md` and Claude Code integration assets.

## Open / unresolved

- Historical worklogs predate the evidence format and are intentionally not
  retrofitted. The checker validates worklogs passed for current feature work.

## Decisions

- Cog must be used before implementation, not reconstructed afterward.
- Work is executed through node claims and meaningful close outputs.
- A failed Cog preflight blocks tracked-file edits unless the user explicitly
  opts out for that request.

## Verification status

- `scripts/check-cog-worklog.sh docs/worklog/2026-08-09-cog-workflow-enforcement.md` passes.
- `cargo test --workspace` passes: 165 tests, 0 failures.
- `git diff --check` passes.

## Next

- Use the policy on the next non-trivial change and include graph evidence in its
  worklog and final response.
