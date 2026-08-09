---
name: spec
description: Draft or revise a technical spec under docs/specs/ through a structured, round-based interview that drives every open decision to a settled answer and sharpens the domain model (DOMAIN.md glossary + ADRs) as it goes. Use when the user asks to draft, write, or revise a spec, design a system or subsystem, or spec out an idea.
---

# Spec

Our spec methodology. Draft or revise a technical specification by interviewing the user to a shared understanding, sharpening the domain model as you go, and recording the approved result as a spec under `docs/specs/`. A raw idea is a valid starting point.

Three things happen at once:

1. **The interview** drives every open decision to a settled answer.
2. **The domain model** — the `DOMAIN.md` glossary and any ADRs — is sharpened and written down inline.
3. **The spec** is written once, at the end, when understanding is shared.

## Design stance

Prefer the most architecturally correct, modular, and sustainable design. Cog's first principle is **minimal**: every feature earns its place by solving a stated problem. Challenge scope that does not. Do not optimize for the smallest change unless the user asks for that trade-off.

## Read first

- `CLAUDE.md` — conventions, invariants, and the mandatory Cog preflight. Create
  and show the spec-work graph before making tracked-file edits.
- `DOMAIN.md` — the glossary / ubiquitous language. May not exist yet; create it lazily (see below).
- `docs/specs/` — existing specs. Revise the authoritative one; do not duplicate it.
- `docs/decisions/` — existing ADRs. Do not contradict one without naming the conflict.
- Enough code to tell current state from intended state. Finding facts is your job, not the user's (see below).

## The interview

Map the design as a **decision tree**: every decision branches into the decisions that hang off it. Work the tree in **rounds**.

The **frontier** is every decision whose prerequisites are already settled — the questions you can ask *now* without guessing at answers you have not heard yet. Ask the whole frontier in one round. Number each question and give your recommended answer:

```
❓ **Q1 — <question title>**: <question body; choices; the context needed to answer>

➡️ <your recommended answer>
```

Then wait for the user's answers. Each round's answers reshape the tree — settled decisions push the frontier outward and unblock questions that depended on them. Recompute the frontier and ask the next round. A question whose answer depends on another question still open in this round belongs to a *later* round, not this one.

The decisions are the user's — put each to them and wait. The interview is done when the frontier is empty: every branch of the tree visited, nothing left silently assumed. Do not write the spec until the user confirms you have reached a shared understanding.

## Find facts yourself

Finding *facts* is your job, never the user's. When a frontier question needs a fact from the environment — the filesystem, the code, a doc, a library's behavior — dispatch a sub-agent to find it. Do not ask the user for anything you could look up. Do not block on it: a running exploration is an unsettled prerequisite, so only the questions downstream of it wait for the sub-agent — ask the rest of the frontier now.

## Sharpen the domain model as you go

Actively build and sharpen the domain model while you interview — do not defer it to the end.

- **Challenge against the glossary.** When a term conflicts with `DOMAIN.md`, call it out at once. "`DOMAIN.md` defines *closed* as X, but you seem to mean Y — which is it?"
- **Sharpen fuzzy language.** When a term is vague or overloaded, propose a precise canonical term. "You say *task* — the Node, or its content? Those are different things."
- **Stress-test with scenarios.** Probe relationships with specific edge-case scenarios that force the user to be precise about the boundaries between concepts.
- **Cross-reference the code.** When the user states how something works, check that the code agrees. Surface any contradiction.
- **Write `DOMAIN.md` inline.** The moment a term resolves, update `DOMAIN.md` — do not batch. It is a glossary and nothing else: no implementation detail, no decisions, no scratch notes.

## ADRs — offer sparingly

Offer to record an ADR only when all three hold:

1. **Hard to reverse** — changing your mind later costs real work.
2. **Surprising without context** — a future reader will wonder "why did they do it this way?"
3. **A real trade-off** — genuine alternatives existed and you picked one for specific reasons.

If any is missing, skip it. Write ADRs to `docs/decisions/` using the light format in `docs/decisions/0000-template.md`: a title and 1–3 sentences; add Status, Considered Options, or Consequences only when they earn their place. Number sequentially — scan `docs/decisions/` for the highest `NNNN` and increment. ADRs are append-only: do not rewrite an accepted one; supersede it with a new ADR.

## DOMAIN.md format

Root-level glossary of this project's ubiquitous language. Created lazily — write it when the first term resolves.

```md
# Domain

<one or two sentences on what this project is>

## Language

**Node**:
A single unit of work in a graph.
_Avoid_: task, step, item

**Graph**:
A directed acyclic set of related nodes.
_Avoid_: workflow, plan, epic
```

Rules: be opinionated (pick one word, list the rivals under `_Avoid_`); keep definitions tight (1–2 sentences, what it *is*); include only terms specific to this project, not general programming concepts.

## Write the spec

When the frontier is empty and the user confirms shared understanding — not before — write the spec. Mark a new or materially revised spec `DRAFT`. Update `Last updated` and Revision History on revisions.

Write declaratively: describe what the system *is* or *will be*, not implementation steps. Fixed section order:

1. **Builds On** — specs this one depends on; one sentence each on WHY and HOW. Omit the section if there are none.
2. **Overview** — the purpose and every named entity the spec introduces. Introduce each before a later section references it.
3. **Behaviors** — the contract a reader needs to use this subsystem correctly.
4. **Data Model** — types, tables, ownership. Name the single owner of each piece of state.
5. **Interfaces** — the API/CLI/message surface. Mark "None" where a subsection does not apply.
6. **State Machine** (optional) — states, transitions, terminal states.
7. **Constraints** — invariants, limits, non-goals.
8. **Revision History**.

Use status markers (`SHIPPED`, `ACTIVE`, `DRAFT`) so a reader knows what is built versus proposed.

## Run design reviews

Once the spec is written, spawn both reviewers in parallel via the Agent tool before handing off:

- Correctness: [adversarial-review.md](adversarial-review.md)
- Architecture: [architecture-review.md](architecture-review.md)

Inline the drafted spec text in each prompt — a reviewer may resolve repo paths against a different checkout — and pass committed cross-references (other specs, ADRs) as paths. Return both reviews to the user **verbatim and labeled**. Do not silently adjudicate or revise from them; the user triages what to act on. Skip the reviews only when the user explicitly asks to.

## Output paths

- Subsystem overview: `docs/specs/{subsystem}/spec-{subsystem}.md`
- Component within a subsystem: `docs/specs/{subsystem}/spec-{name}.md`
- Cross-cutting foundational spec: `docs/specs/spec-{name}.md`

For a new subsystem, add it to `CLAUDE.md`. For an existing subject, edit the authoritative spec in place.

## Guardrails

- Keep it lean; target 1–2 pages. Longer is a signal to split into sibling specs.
- Do not guess facts — dispatch a sub-agent. Do not guess decisions — ask the user and wait.
- Do not invent requirements; surface missing decisions instead.
- No duplication: reference `DOMAIN.md` terms and existing specs/ADRs rather than restating them.
- Do not act on the design until the user confirms shared understanding.
