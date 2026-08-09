---
name: implement
description: Implement an approved spec — build the code, keep the README, spec, and glossary current, note deviations, and drive the build/test/review loop. Use when the user asks to implement, build, or code up a spec or a part of one.
---

# Implement

Turn a spec into working, tested code. Keep the spec, glossary, and records in
sync as you go, and surface deviations rather than absorbing them silently — that
is cog's whole premise.

## Driving a cog graph

Every non-trivial implementation must be planned into a **cog graph** before
tracked-file edits (via `/plan` or an equivalent import), per root `CLAUDE.md`.
Execute that graph rather than working freehand. If no graph exists, create and
show it first; if Cog is unavailable, stop. Never reconstruct one afterward.

Preconditions: a running `cogd` (see `/plan`); use actor `claude-code` for claims.
Loop until the graph is `Complete` — its omega closes:

1. **Read the frontier.** `cog graph ready <graph>` is exactly the tasks that can
   run now.
2. **Dispatch.** For each ready node — in parallel where they are file-independent
   — `cog node claim <node> --actor <you>`, read `cog node get <node>` for its
   content, and spawn a **subagent** to execute that unit, running the per-unit loop
   below on the node's `description` / `done_when`. One subagent per ready node
   exploits the frontier. When two ready nodes may touch the same files, serialize
   them or give each subagent an isolated worktree.
3. **Record the outcome.** On success, close the node with `--resolution done`
   and meaningful `--output <json>`. On failure, close it as `failed` with useful
   output (or release it) and surface why. The graph log keeps either record.
4. **Deviate explicitly.** If a unit reveals new work or a wrong dependency,
   change the graph before doing it — `cog node add` / `cog edge add` /
   `cog edge remove` — and add a graph note. Use a node note for a local
   deviation. That record is the reason cog exists.
5. Recompute the frontier and continue. When only omega remains ready, claim and
   close it — the graph is `Complete`.

Each node's execution still follows the per-unit loop (boundary tests first,
build/check/`/code-review`, deviations noted): the graph orchestrates, and the
loop is what happens inside each node.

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

## Keep the README current

Every new feature must update root `README.md` in the same implementation. Treat
the README change as part of the feature's acceptance criteria, not optional
cleanup after code completion. Do not close the feature's final work node or omega
until the README accurately covers the shipped behavior.

Audit the existing README before editing so information lands in the right place
without duplication. At minimum, document each applicable surface:

- the feature's user-facing concept and why it exists;
- new or changed CLI commands and important response shapes;
- one copy-paste workflow showing normal use;
- constraints, lifecycle behavior, and compatibility or migration changes that
  could surprise an existing user.

Verify command names and examples against the implemented CLI. If a feature is
strictly internal, still update the README's architecture/development guidance so
the new capability is discoverable to maintainers.

## Hand off

- Report what is actually green versus assumed — honestly, including what was
  skipped or is unverified.
- Run `/worklog`, validate it with `scripts/check-cog-worklog.sh`, and report the
  graph id, complete status, and final frontier render.

## Guardrails

- Implement what the spec says; do not invent requirements or gold-plate.
- Keep units small and focused; a file that sprawls is doing too much.
