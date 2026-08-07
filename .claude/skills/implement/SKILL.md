---
name: implement
description: Implement an approved spec — build the code, keep the spec and glossary current, note deviations, and drive the build/test/review loop. Use when the user asks to implement, build, or code up a spec or a part of one.
---

# Implement

Turn a spec into working, tested code. Keep the spec, glossary, and records in
sync as you go, and surface deviations rather than absorbing them silently — that
is cog's whole premise.

## Driving a cog graph

When the work has been planned into a **cog graph** (via `/plan`), execute the
graph rather than working freehand — this makes parallelism explicit and records
progress and deviations durably. This is cog running cog's own work.

Preconditions: a running `cogd` (see `/plan`); use an actor id (your agent name)
for claims. Loop until the graph is `Complete` — its omega closes:

1. **Read the frontier.** `cog graph ready <graph>` is exactly the tasks that can
   run now.
2. **Dispatch.** For each ready node — in parallel where they are file-independent
   — `cog node claim <node> --actor <you>`, read `cog node get <node>` for its
   content, and spawn a **subagent** to execute that unit, running the per-unit loop
   below on the node's `description` / `done_when`. One subagent per ready node
   exploits the frontier. When two ready nodes may touch the same files, serialize
   them or give each subagent an isolated worktree.
3. **Record the outcome.** On success, `cog node close <node> --resolution done`.
   On failure, `cog node close <node> --resolution failed` (or release it) and
   surface why. The graph log keeps the record either way.
4. **Deviate explicitly.** If a unit reveals new work or a wrong dependency, change
   the graph — `cog node add` / `cog edge add` / `cog edge remove` — and note it.
   The graph is meant to be mutated as reality diverges from the plan; that record
   is the reason cog exists.
5. Recompute the frontier and continue. When only omega remains ready, claim and
   close it — the graph is `Complete`.

Each node's execution still follows the per-unit loop (boundary tests first,
build/check/`/code-review`, deviations noted): the graph orchestrates, the loop is
what happens inside each node. Without a graph, implement the spec directly, as
below.

## Read first

- The spec(s) named for implementation.
- `DOMAIN.md` and the ADRs the spec cites.
- The existing code the change touches.

Do not gate on spec status — a `DRAFT` spec is fine to implement when the user
asks for it.

## Define the boundary first

Before implementing a module, define its interface / seam / contract — the shape
other code depends on. Then write the tests that validate that boundary, **first,
before any implementation behind it**. These boundary tests pin what the module
must honor; they precede the build loop.

## The loop

With the boundary tests in place, build the implementation in small, focused
units. For each unit, run the whole loop before moving to the next:

1. **Build** — match the surrounding style and idiom. Model the domain in the type
   system so **illegal states are unrepresentable** — this is a core item, not a
   nicety.
2. **Check** — `cargo check` / `cargo test`; green before proceeding.
3. **Review** — run `/code-review` on the working diff and address the findings.
   Code review is part of the loop, not a final gate.

Do not batch units past a red check or unaddressed review findings.

## Tests

- **Boundary tests come first** (see above) — written before the implementation
  behind the seam.
- During the loop, add **property and unit tests as needed**: property tests for
  invariants and derivations, unit tests for specific cases.
- Test the deterministic parts directly: id hashing; and, since derivation lives
  in SQL ([ADR-0004](../../../docs/decisions/0004-derivation-lives-in-sql.md)), the
  derivation views against a real SQLite fixture — there is no pure core to
  unit-test.

## Domain language

- Use `DOMAIN.md` terms for types, functions, and modules — the ubiquitous
  language shows up in the code.
- If implementation reveals a new term, add it to `DOMAIN.md` and **note that you
  did**.

## Deviations

Implementation always diverges from the plan somewhere. Handle it explicitly:

- A change **behind a module's seam** — internal data shapes, private helpers — is
  your call. Data-shape changes are fine as long as they do not escape the module.
  Make the change and **note it**.
- A change to a **contract, invariant, public interface, or seam** — anything that
  escapes the module — is not yours to make. Stop and return to `/spec`.
- Never let code and spec drift silently. **Do not mint ADRs** — that is the spec
  flow's job. Implement *notes* deviations: to the user, and captured at the next
  `/worklog`.

## Keep the spec current

- Flip status markers as pieces land: `DRAFT` → `ACTIVE` → `SHIPPED`.
- Update the spec's `Last updated` and Revision History whenever the spec changes.

## Hand off

- Report what is actually green versus assumed — honestly, including what was
  skipped or is unverified.
- Offer `/worklog` to checkpoint the session and update `docs/backlog.md`.

## Guardrails

- Implement what the spec says; do not invent requirements or gold-plate.
- Keep units small and focused; a file that sprawls is doing too much.
