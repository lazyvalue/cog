---
name: spec
description: Draft or revise a technical spec under docs/specs/ — explore approaches, present the design, and write the spec file. Use when the user asks to draft, write, or revise a spec, design a system or subsystem, or spec out an idea.
---

# Spec Drafter

Draft or revise a technical specification for Cog by thinking with the user, resolving the design decisions, and recording the approved result. A raw idea is a valid starting point.

## Design stance

Prefer the most architecturally correct, modular, and sustainable design. Do not optimize for the smallest change unless the user asks for that trade-off. Cog's first principle is **minimal**: every feature must earn its place by solving a stated core problem. Challenge scope that does not.

## Read first

Before drafting:

1. `CLAUDE.md` — project conventions, domain model, and invariants.
2. Existing specs in `docs/specs/` — understand current technical state and avoid contradiction. Revise the authoritative spec instead of creating a duplicate.
3. Existing ADRs in `docs/decisions/` — do not contradict an accepted decision without naming the conflict.
4. Enough of the current code to distinguish current state from intended state.

The user describes what to spec; their description is the source of intent. Ask clarifying questions only when scope or purpose is genuinely unclear.

## Workflow

Create a task for each step and complete them in order.

1. **Understand the input.** Read the sources above. Determine whether this is a new spec or a revision. Distinguish current state, intended state, and unresolved decisions.
2. **Map the decisions.** In one concise message, list the decisions that materially shape the design, the open questions, and your current lean. If the request contains independent subsystems, propose a split before refining details.
3. **Resolve decisions.** Work through one question at a time. For consequential choices, present two or three approaches with trade-offs and lead with the recommended one.
4. **Present the design.** Walk through architecture, boundaries, data flow, failure handling, and verification in sections sized to their complexity. Get user approval as the design takes shape.
5. **Write the spec.** Use the shape in § Spec shape. Mark a new or materially revised spec `DRAFT`. Update `Last updated` and Revision History on revisions. For every stateful artifact, enumerate all states and transitions, include terminal states, and name the durable owner of each piece of state.
6. **Self-review.** Remove placeholders, contradictions, accidental scope, undefined terms, and stale references. Confirm every cited path, interface, and current-state claim against the code.
7. **Run design reviews.** Spawn the two reviewers in parallel via the Agent tool:
   - Correctness: [adversarial-review.md](adversarial-review.md)
   - Architecture: [architecture-review.md](architecture-review.md)

   Inline the drafted spec text in each prompt (reviewers may resolve paths against a different checkout). Pass committed cross-references as paths. Return both reviews to the user verbatim and labeled. Do not silently adjudicate or revise from them.
8. **Hand off.** Give the user the spec path and both review outputs. The user reviews and approves; Cog has no separate plan/implement flow, so the user takes the approved spec to a coding session directly.

## Spec shape

Write declaratively — describe what the system *is* or *will be*: its behaviors, data model, interfaces, and constraints. Do not write implementation steps ("first install X, then configure Y").

Fixed section order:

1. **Builds On** — specs this one depends on. One sentence each: WHY it is relevant and HOW this spec interacts with it. Omit the section entirely if there are no dependencies.
2. **Overview** — the purpose and the named entities (state machines, types, commands) the spec introduces. Introduce every named entity here before a later section references it. Forward references are a structural failure.
3. **Behaviors** — the contract a reader needs to use this subsystem correctly.
4. **Data Model** — types, tables, ownership. Name the single owner of each piece of state.
5. **Interfaces** — the API/CLI/message surface. Mark "None" explicitly where a subsection does not apply.
6. **State Machine** (optional) — states, transitions, terminal states.
7. **Constraints** — invariants, limits, non-goals.
8. **Revision History**.

Use status markers (`SHIPPED`, `ACTIVE`, `DRAFT`) on bullets or subsections so a reader knows what is built versus proposed.

## Output

- Subsystem overview: `docs/specs/{subsystem}/spec-{subsystem}.md`
- Component within a subsystem: `docs/specs/{subsystem}/spec-{name}.md`
- Cross-cutting foundational spec: `docs/specs/spec-{name}.md`

For a new subsystem, add it to `CLAUDE.md`. For an existing subject, edit the authoritative spec in place and update its Revision History.

## Guardrails

- Describe the target system and its contracts, not an implementation checklist.
- Keep it lean. Target 1–2 pages. If it runs longer, that is a signal to split into sibling specs.
- Do not invent requirements. Surface missing decisions instead of filling the gap.
- Do not duplicate content from another spec. Reference it in Builds On.
- Do not contradict an ADR without identifying the conflict. Propose an ADR (`/decision`) when a non-obvious fork is resolved.
