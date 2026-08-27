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

- Read the canonical mandatory workflow in root `CLAUDE.md`. A host todo list is
  not the plan of record.
- The existing operator-owned `cogd` at `http://127.0.0.1:7666` — the `cog`
  client talks to it. If `cog graph list` initially fails, presume sandbox or
  loopback-permission denial, request narrowly scoped authorization, and retry.
  Never start, stop, restart, signal, or otherwise manage `cogd`. If the
  authorized retry still fails, stop before tracked-file edits and surface the
  prerequisite.
- Read the spec (its `Builds On`, `DOMAIN.md` terms, cited ADRs) so the tasks match
  the design.

## Process

1. **Decompose.** Cut the work into units that are each independently executable and
   verifiable. Cut *along dependencies and parallelism*: two units that can run at
   the same time must share no edge; add an edge only when one unit genuinely needs
   another's result. Aim for the smallest set of meaningful units, not the most.
2. **Present the plan.** List the nodes (title + one line), dependency edges, and
   resulting **parallel frontier** — what starts at once and what each closure
   unlocks. The request to plan/implement authorizes materialization; ask for an
   additional approval only if the proposed plan expands or leaves the requested
   scope ambiguous.
3. **Materialize in cog before tracked-file edits** with actor `claude-code`:
   - `cog graph create "<name>" --description "<goal>"` — capture the graph id and
     its `omega`.
   - For each unit, `cog node add <graph> --name "<name>" --content <json>`
     (inline, `@file`, or `-`) — capture each node id. Use the content convention
     below.
   - For each dependency, `cog edge add <graph> <from> <to>`.
   - Wire every terminal unit (no dependents) to omega:
     `cog edge add <graph> <terminal> <omega>` — so the graph completes when the
     work does and nothing is a silent island.
4. **Show the materialized plan.** Report the graph id and
   `cog graph render <graph> --frontiers` before implementation. The next step is
   `/implement <graph-id>`.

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
- `/plan` builds and shows the graph; it does not run tasks. Execution is
  `/implement`.
