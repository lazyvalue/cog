# Worklog: implement hierarchical topics

**Date:** 2026-08-23
**Branches touched:** main (0157045; uncommitted implementation work)

## Cog execution evidence

- Graph id: `ip4`

### Initial render

```text
graph implement-hierarchical-topics (frontiers)
frontier 0: Build core Topic and communication contracts [open]
frontier 1: Implement durable Topic bindings and locators [open]
frontier 2: Implement durable Mailing Lists and subscriptions [open]
frontier 3: Merge Mailing List delivery into the broker [open], Expose Topic and Mailing List HTTP APIs [open]
frontier 4: Add Topic and Mailing List CLI surface [open]
frontier 5: Verify and review hierarchical Topics end to end [open]
frontier 6: Activate Topic spec and finalize evidence [open]
frontier 7: omega [open] (omega)
```

### Node execution

- `fvgd` `Build core Topic and communication contracts`: claimed → closed;
  output: validated Topic/locator/Mailing List types and pure source-aware
  delivery planning; 31 core tests pass.
- `tcm3` `Implement durable Topic bindings and locators`: claimed → closed;
  output: migration `0008`, immutable/tombstoned bindings, paginated discovery,
  exact expansion, atomic creation bindings, and kind-aware locators.
- `d4us` `Implement durable Mailing Lists and subscriptions`: claimed → closed;
  output: durable archives/subscriptions, future-only cursors, subscriber-only
  publication, shared communication event allocation, and reference expansion.
- `cq7m` `Merge Mailing List delivery into the broker`: claimed → closed;
  output: globally ordered cross-source batching with source-specific cursor
  advancement/blocking and sender exclusion.
- `dhoh` `Expose Topic and Mailing List HTTP APIs`: claimed → closed; output:
  complete dedicated resources, atomic creation topics, transparent compatible
  locators/references, pagination, error mapping, and broker wakeups.
- `oc4d` `Add Topic and Mailing List CLI surface`: claimed → closed; output:
  complete command mapping, repeatable topics, encoded locators, replay options,
  and locator references; 60 CLI tests pass.
- `jwds` `Verify and review hierarchical Topics end to end`: claimed → closed;
  output: formatting, strict Clippy, 224 workspace tests, migration checks, clean
  diff, and inline review pass after fixing one cursor-isolation test gap.
- `1wes` `Activate Topic spec and finalize evidence`: claimed → closed; output:
  ACTIVE spec, README/repository guidance/backlog updates, and provisional
  implementation worklog with clean documentation checks.
- `yi8r` `omega`: claimed → closed; output: implementation, review,
  documentation, and verification complete.

### Notes

- Graph seq `14`, topic `deviation`: current session policy prohibited subagent
  delegation, so implementation and review ran locally and serially through the
  same Cog claim/close discipline.
- `jwds`, note seq `1`, topic `finding`: inline review found one missing regression
  around list-owned block skipping. The added test proves only the subscription
  cursor advances; no findings remain.
- No agent started, stopped, restarted, signaled, or otherwise managed the
  operator-owned `cogd`. HTTP fixtures used only ephemeral loopback listeners.

### Final status

- Status: `complete`

```text
graph implement-hierarchical-topics (frontiers)
frontier 0: Build core Topic and communication contracts [done]
frontier 1: Implement durable Topic bindings and locators [done]
frontier 2: Implement durable Mailing Lists and subscriptions [done]
frontier 3: Merge Mailing List delivery into the broker [done], Expose Topic and Mailing List HTTP APIs [done]
frontier 4: Add Topic and Mailing List CLI surface [done]
frontier 5: Verify and review hierarchical Topics end to end [done]
frontier 6: Activate Topic spec and finalize evidence [done]
frontier 7: omega [done] (omega)
```

## Built (with status)

- `spec-topics` is ACTIVE and implemented across `cog-core`, `cog-store`,
  `cog-server`, and `cog-cli`.
- Migration `0008_topics_mailing_lists.sql` adds permanent Topic bindings,
  Mailing Lists, subscriptions, entries, source-aware delivery blocks, and
  polymorphic communication references while preserving existing Mail event IDs.
- Topic Addresses provide transparent, kind-checked aliases for Graphs,
  Bulletins, and Mailing Lists. Mailing List delivery shares direct Mail's global
  event sequence while retaining independent durable subscription cursors.

## Open / unresolved

- The running operator-owned server still has its currently loaded binary and
  schema. Migration `0008` will apply when the operator next restarts it; this
  implementation did not manage that process.
- Additional Topic-addressable object kinds, prefix subscriptions, content
  filters, authentication, and federation remain deferred in the backlog.

## Decisions

- ADR-0010: Topic Addresses are immutable bindings — historical addresses never
  drift or become reusable.
- ADR-0011: Mailing Lists are distinct communication objects — Mail participant
  immutability and Bulletin fetch-only semantics stay unconditional.

## Verification status

- `cargo fmt --all --check` passes.
- `cargo clippy --workspace --all-targets -- -D warnings` passes.
- `cargo test --workspace` passes: 224 tests across unit, store, migration,
  concurrency/property, HTTP, broker, and CLI suites.
- `git diff --check` passes.
- `scripts/check-cog-worklog.sh docs/worklog/2026-08-23-implement-hierarchical-topics.md`
  passes.

## Next

- The operator can restart the already-owned `cogd` at their convenience to load
  the new binary and apply migration `0008`; agents must not perform that action.
