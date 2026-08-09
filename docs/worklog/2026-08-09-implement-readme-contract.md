# Worklog: implement README contract

**Date:** 2026-08-09
**Branches touched:** current branch

## Cog execution evidence

- Graph id: `utj`

### Initial render

```text
graph (frontiers)
frontier 0: Require README updates in implement [open]
frontier 1: Complete graph-notes README coverage [open]
frontier 2: Verify documentation contract [open]
frontier 3: omega [open] (omega)
```

### Node execution

- `7t1` `Require README updates in implement`: claimed → closed; output: `{"artifact":".claude/skills/implement/SKILL.md","acceptance_gate":"Every new feature updates README.md before final work node or omega closes"}`
- `pfj` `Complete graph-notes README coverage`: claimed → closed; output: `{"artifact":"README.md","coverage":["ownership","response shapes","log ordering","lifecycle","immutability","clone/import exclusion","compatibility rename"]}`
- `p5z` `Verify documentation contract`: claimed → closed; output: `{"verification":["skill gate present","README coverage present","CLI help matches","diff check passed"]}`
- `8qb` `omega`: claimed → closed; output: `{"outcome":"The implement skill enforces README maintenance and graph notes are fully documented."}`

### Notes

- Graph, seq `6`, topic `deviation`: a double-quoted search pattern interpreted Markdown backticks as shell substitution; the attempted `README.md` command failed without changing state, and verification was rerun safely.
- Graph, seq `7`, topic `decision`: README maintenance is part of feature acceptance and must finish before the final work node or omega closes.

### Final status

- Status: `complete`

```text
graph (frontiers)
frontier 0: Require README updates in implement [done]
frontier 1: Complete graph-notes README coverage [done]
frontier 2: Verify documentation contract [done]
frontier 3: omega [done] (omega)
```

## Built (with status)

- `/implement` now requires every new feature to update root `README.md` and
  defines the minimum user-facing coverage.
- Graph notes documentation now covers ownership, response shapes, log ordering,
  lifecycle and seal behavior, immutability, cloning/import behavior, and the
  `read-node-notes` compatibility change.

## Open / unresolved

- None.

## Decisions

- README maintenance is an acceptance gate, not post-feature cleanup.
- Internal-only features still update README architecture/development guidance.

## Verification status

- CLI help contains `add-note`, `read-notes`, and `read-node-notes` exactly as
  documented.
- Required skill language and README behaviors were verified with literal
  searches.
- `scripts/check-cog-worklog.sh docs/worklog/2026-08-09-implement-readme-contract.md` passes.
- `git diff --check` passes.
- No Rust changed in this task; the preceding workspace run remains green at 165
  tests.

## Next

- Apply the README acceptance gate to the next feature implementation.
