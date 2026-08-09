# Worklog: Claude-compatible Cog policy

**Date:** 2026-08-09
**Branches touched:** current branch

## Cog execution evidence

- Graph id: `i2u`

### Initial render

```text
graph (frontiers)
frontier 0: Make CLAUDE.md canonical [open]
frontier 1: Align Claude integration assets [open], Bridge other agents and evidence [open]
frontier 2: Verify Claude-compatible enforcement [open]
frontier 3: omega [open] (omega)
```

### Node execution

- `d3c` `Make CLAUDE.md canonical`: claimed → closed; output: `{"artifact":"CLAUDE.md","canonical":true}`
- `hah` `Align Claude integration assets`: claimed → closed; output: `{"artifacts":["integrations/claude-code/CLAUDE.md",".claude/skills/plan/SKILL.md",".claude/skills/implement/SKILL.md",".claude/skills/worklog/SKILL.md",".claude/skills/spec/SKILL.md"]}`
- `jgw` `Bridge other agents and evidence`: claimed → closed; output: `{"artifacts":["AGENTS.md","README.md"],"design":"CLAUDE.md is the single source of truth"}`
- `2dh` `Verify Claude-compatible enforcement`: claimed → closed; output: `{"verification":["canonical policy present","skills aligned","conflicting language absent","worklog checker passed","diff check passed"]}`
- `dd6` `omega`: claimed → closed; output: `{"outcome":"CLAUDE.md and Claude Code integrations canonically enforce the Cog workflow."}`

### Notes

- Graph, seq `8`, topic `decision`: root `CLAUDE.md` is canonical; Claude assets agree with it; `AGENTS.md` is only a discovery bridge.
- Graph, seq `9`, topic `deviation`: early graph mutations used default actor `scott`; after detection, remaining mutations used explicit actor `claude-code`.

### Final status

- Status: `complete`

```text
graph (frontiers)
frontier 0: Make CLAUDE.md canonical [done]
frontier 1: Align Claude integration assets [done], Bridge other agents and evidence [done]
frontier 2: Verify Claude-compatible enforcement [done]
frontier 3: omega [done] (omega)
```

## Built (with status)

- Root `CLAUDE.md` now contains the complete canonical, fail-closed Cog policy.
- The reusable Claude Code fragment and local `/plan`, `/implement`, `/spec`, and
  `/worklog` skills enforce graph-before-edit execution and final evidence.
- `AGENTS.md` now bridges other agent hosts to `CLAUDE.md` without duplicating an
  independently evolving policy.
- `README.md` points Claude Code users at the canonical source.

## Open / unresolved

- None.

## Decisions

- Claude compatibility determines policy ownership: `CLAUDE.md` is authoritative.
- Compatibility files may point to the canonical policy but must not fork it.

## Verification status

- Policy consistency search found every required canonical/Claude marker.
- Conflicting freehand implementation and mandatory second-approval language is
  absent from the Claude policy and skills.
- `scripts/check-cog-worklog.sh docs/worklog/2026-08-09-claude-compatible-cog-policy.md` passes.
- `git diff --check` passes.
- No Rust changed in this correction; the immediately preceding workspace run
  remains green at 165 tests.

## Next

- Use explicit `--actor claude-code` on every Claude-driven Cog mutation.
