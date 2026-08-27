# Worklog: spec hierarchical topics

**Date:** 2026-08-23
**Branches touched:** main (0157045; uncommitted specification work)

## Cog execution evidence

- Graph id: `k4u`

### Initial render

```text
graph spec-hierarchical-topics (frontiers)
frontier 0: Record settled Topic and Mailing List domain [open]
frontier 1: Draft hierarchical Topic specification [open]
frontier 2: Review Topic architecture and minimality [open], Adversarially review Topic specification [open]
frontier 3: Triage reviews and finalize Topic draft [open]
frontier 4: omega [open] (omega)
```

### Node execution

- `vb07` `Record settled Topic and Mailing List domain`: claimed → closed;
  output records Topic, Topic Address/Binding, Mailing List/Entry/Subscription,
  Note Topic, ADR-0010, and ADR-0011.
- `g99g` `Draft hierarchical Topic specification`: claimed → closed; output:
  `docs/specs/spec-topics.md` DRAFT with required sections and clean diff.
- `nit1` `Adversarially review Topic specification`: claimed → closed; output:
  `REVISE`, four findings.
- `3jbf` `Review Topic architecture and minimality`: claimed → closed; output:
  `STRENGTHEN`, four findings.
- `k8w3` `Triage reviews and finalize Topic draft`: claimed → closed; output:
  all findings adopted and evidence validated.
- `iax8` `omega`: claimed → closed; output: reviewed Topic/Mailing List contract
  ready for implementation planning.

### Notes

- Graph seq `9`, topic `deviation`: reviewer roles ran inline because current
  session policy prohibited subagent delegation; both reviews were shown verbatim.
- Review node notes preserve the adversarial and architecture findings. The user
  approved adopting all findings, including paginated Topic summaries.

### Final status

- Status: `complete`

```text
graph spec-hierarchical-topics (frontiers)
frontier 0: Record settled Topic and Mailing List domain [done]
frontier 1: Draft hierarchical Topic specification [done]
frontier 2: Review Topic architecture and minimality [done], Adversarially review Topic specification [done]
frontier 3: Triage reviews and finalize Topic draft [done]
frontier 4: omega [done] (omega)
```

## Built (with status)

- `docs/specs/spec-topics.md` is DRAFT and records the approved hierarchical
  Topic, transparent locator, immutable binding, and Mailing List contracts.
- `DOMAIN.md` distinguishes Topic from Note Topic and defines the new nouns.
- ADR-0010 and ADR-0011 capture immutable Topic Bindings and a dedicated Mailing
  List object model.

## Open / unresolved

- Implementation is intentionally delegated to a separate Cog plan.

## Decisions

- ADR-0010: Topic Addresses are immutable bindings — stable historical meaning.
- ADR-0011: Mailing Lists are distinct communication objects — preserve Mail and
  Bulletin lifecycle invariants.

## Verification status

- Required section order and cross-references are present.
- `git diff --check` passes for specification artifacts.
- `scripts/check-cog-worklog.sh docs/worklog/2026-08-23-spec-hierarchical-topics.md`
  passes.

## Next

- Materialize and execute the implementation graph for `spec-topics`.
