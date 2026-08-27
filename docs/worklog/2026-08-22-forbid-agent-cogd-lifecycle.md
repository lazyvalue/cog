# Worklog: forbid agent-managed cogd lifecycle

**Date:** 2026-08-22
**Branches touched:** main (0157045; uncommitted policy documentation)

## Cog execution evidence

- Graph id: `9c1`

### Initial render

```text
graph forbid-agent-cogd-lifecycle (frontiers)
frontier 0: Update canonical and skill instructions [open]
frontier 1: Verify policy consistency and evidence [open]
frontier 2: omega [open] (omega)
```

### Node execution

- `pxk0` `Update canonical and skill instructions`: claimed → closed; output:
  `{"files":["CLAUDE.md",".claude/skills/plan/SKILL.md"],"policy":["use existing 127.0.0.1:7666 server","retry initial failures with scoped loopback authorization","never start stop restart signal or manage cogd"],"preserved":"pre-existing CLAUDE.md routine-operations change"}`
- `nht3` `Verify policy consistency and evidence`: claimed → closed; output:
  `{"checks":{"targeted_diff":"reviewed","active_instruction_search":"no contradictory start authorization","unrelated_changes":"preserved"},"worklog":"docs/worklog/2026-08-22-forbid-agent-cogd-lifecycle.md","post_omega":"insert actual final render and run worklog checker"}`
- `eqd3` `omega`: claimed → closed; output:
  `{"outcome":"Agent and planning instructions now require the existing Cog server at 127.0.0.1:7666, retry permission failures with scoped authorization, and categorically forbid agent-managed cogd lifecycle."}`

### Notes

- Graph, seq `9`, topic `decision`: repository agents use only the existing Cog
  server at `http://127.0.0.1:7666`, treat initial access failures as sandbox or
  loopback-permission issues, and never manage the `cogd` lifecycle.
- Node `nht3`, seq `1`, topic `deviation`: final status and render were inserted
  and validated after omega so the worklog records actual, not projected,
  completion evidence.

### Final status

- Status: `complete`

```text
graph forbid-agent-cogd-lifecycle (frontiers)
frontier 0: Update canonical and skill instructions [done]
frontier 1: Verify policy consistency and evidence [done]
frontier 2: omega [done] (omega)
```

## Built (with status)

- `CLAUDE.md` now makes the existing port-7666 server operator-owned
  infrastructure and prohibits agents from starting, stopping, restarting,
  signaling, or otherwise managing it.
- `.claude/skills/plan/SKILL.md` now requires a scoped loopback-permission retry
  before declaring Cog unavailable and removes its former instruction to start a
  server.
- `AGENTS.md` remains an unchanged bridge to the canonical `CLAUDE.md` policy.

## Open / unresolved

- None. `docs/backlog.md` is unchanged because this correction leaves no future
  product work.

## Decisions

- No ADR. This is an explicit repository operating policy, not a product
  architecture decision.

## Verification status

- The targeted diff and an active-instruction search show no remaining agent or
  skill instruction that authorizes starting `cogd`.
- `scripts/check-cog-worklog.sh docs/worklog/2026-08-22-forbid-agent-cogd-lifecycle.md`
  passes.

## Next

- None.
