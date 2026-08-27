# Worklog: spec agent mail

**Date:** 2026-08-22
**Branches touched:** main (0157045; uncommitted specification work)

## Cog execution evidence

- Graph id: `vek`

### Initial render

```text
graph spec-agent-mail (frontiers)
frontier 0: Settle agent-mail domain and behavior [open]
frontier 1: Draft the agent-mail specification [open]
frontier 2: Adversarially review the draft [open], Review architecture and minimality [open]
frontier 3: Triage reviews and finalize evidence [open]
frontier 4: omega [open] (omega)
```

### Node execution

- `e36d` `Settle agent-mail domain and behavior`: claimed/released across interview
  rounds → closed; output: `{"outcome":"Agent-mail interview complete; all decisions through Q49 accepted and DOMAIN.md sharpened inline."}`
- `7haq` `Draft the agent-mail specification`: claimed → closed; output:
  `{"spec":"docs/specs/spec-agent-mail.md","adrs":["docs/decisions/0008-object-ids-live-with-domain-owners.md","docs/decisions/0009-embed-the-local-agent-broker.md"],"status":"DRAFT"}`
- `dmrn` `Adversarially review the draft`: claimed → closed; output:
  `{"verdict":"REVISE","triage":"all adopted"}`
- `yrrd` `Review architecture and minimality`: claimed → closed; output:
  `{"verdict":"STRENGTHEN","triage":"all adopted"}`
- `878u` `Triage reviews and finalize evidence`: claimed → closed; output:
  `{"review_triage":"all adversarial and architecture findings adopted","verification":["git diff --check","required section order","ADR and spec paths exist"]}`
- `xfv8` `omega`: claimed → closed; output: `{"outcome":"Agent Mail contract is settled, documented, adversarially and architecturally reviewed, and ready for implementation planning."}`

### Notes

- Graph and interview-node `decision` notes record accepted choices for Mail,
  Bulletins, object references, address lifecycle, presence, provider behavior,
  delivery cursors, failure policy, limits, and V1 non-goals.
- Node `878u`, seq `1`, topic `deviation`: reviewer roles were performed inline
  because the active session policy prohibited spawning reviewer subagents; both
  results were shown verbatim and all findings were adopted.

### Final status

- Status: `complete`

```text
graph spec-agent-mail (frontiers)
frontier 0: Settle agent-mail domain and behavior [done]
frontier 1: Draft the agent-mail specification [done]
frontier 2: Adversarially review the draft [done], Review architecture and minimality [done]
frontier 3: Triage reviews and finalize evidence [done]
frontier 4: omega [done] (omega)
```

## Built (with status)

- `docs/specs/spec-agent-mail.md` is DRAFT and contains the accepted complete
  contract for local Agent Mail and brokered Codex/Claude delivery.
- `DOMAIN.md` defines the new ubiquitous language.
- ADR-0008 and ADR-0009 record the stable object-ID and embedded-broker choices.
- `CLAUDE.md` lists the new draft feature spec.

## Open / unresolved

- Implementation is intentionally separate and begins in a new Cog graph.

## Decisions

- ADR-0008: object IDs live with domain owners — avoids a central lifecycle
  registry while making every durable Cog object referenceable.
- ADR-0009: embed the local agent broker — matches the current single-host
  deployment while preserving an extractable provider-driver seam.

## Verification status

- `git diff --check` passes; all required spec sections and referenced new files
  exist; both design reviews were triaged into the draft.
- `scripts/check-cog-worklog.sh docs/worklog/2026-08-22-spec-agent-mail.md` passes.

## Next

- Plan and implement `spec-agent-mail` end to end.
