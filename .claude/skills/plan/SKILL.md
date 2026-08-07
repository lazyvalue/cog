---
name: plan
description: Decompose an approved spec (or body of work) into a cog graph of tasks — nodes are units of work, edges are dependencies — so /implement can execute it with visible parallelism. Use when the user asks to plan work, break a spec into tasks, or build a task graph in cog.
---

# Plan

Turn a body of work — usually an ACTIVE or DRAFT spec — into a **cog graph** of
tasks: each node a unit of work, each edge a real dependency, all converging on the
graph's omega node. The graph makes the parallelizable frontier explicit; run it
with `/implement`.

This dogfoods cog: the plan is a cog graph, and executing it is claiming and
closing its nodes.

## Preconditions

- A running `cogd` — the `cog` client talks to it. If `cog graph list` fails with
  "no cog server", start one (`cogd --db <path> &`) or ask the user to.
- Read the spec (its `Builds On`, `DOMAIN.md` terms, cited ADRs) so the tasks match
  the design.

## Process

1. **Decompose.** Cut the work into units that are each independently executable and
   verifiable. Cut *along dependencies and parallelism*: two units that can run at
   the same time must share no edge; add an edge only when one unit genuinely needs
   another's result. Aim for the smallest set of meaningful units, not the most.
2. **Present the plan.** List the nodes (title + one line), the dependency edges,
   and the resulting **parallel frontier** — what starts at once, what each closure
   unlocks. Get the user's approval; revise on feedback. Do not build the graph
   until approved.
3. **Materialize in cog** with the `cog` client:
   - `cog graph create "<name>" --description "<goal>"` — capture the graph id and
     its `omega`.
   - For each unit, `cog node add <graph> --content <json>` (inline, `@file`, or
     `-`) — capture each node id. Use the content convention below.
   - For each dependency, `cog edge add <graph> <from> <to>`.
   - Wire every terminal unit (no dependents) to omega:
     `cog edge add <graph> <terminal> <omega>` — so the graph completes when the
     work does and nothing is a silent island.
4. **Hand off.** Report the graph id and the ready set (`cog graph ready <graph>`).
   The next step is `/implement <graph-id>`.

## Node content

Each task node's `content` is JSON a subagent can execute from, standalone:

```json
{
  "title": "<short imperative>",
  "description": "<what to do, with enough context to execute without seeing the other nodes>",
  "done_when": "<how completion is verified — the command(s) or acceptance criteria>",
  "hints": { "spec": "docs/specs/spec-....md", "files": ["..."] }
}
```

`hints` is optional. Keep `description` self-contained: a node is handed to a
subagent that does not see the rest of the graph.

## Guardrails

- Every node traces a path to omega; an unwired node never runs.
- Edges are real dependencies only — over-wiring erases the parallelism the graph
  exists to expose.
- One meaningful, independently-verifiable unit per node; don't shatter the work
  into trivia.
- Don't invent scope beyond the spec; surface gaps instead.
- `/plan` builds the graph; it does not run the tasks. Execution is `/implement`.
