# Worklog: Reliable Coalesced Agent Delivery

**Date:** 2026-08-25
**Branches touched:** main (`0157045`)

## Cog execution evidence

- Graph id: `x7b`

### Initial render

```text
graph reliable-coalesced-agent-delivery (frontiers)
frontier 0: Define coalesced delivery contract [open]
frontier 1: Make provider delivery completion-aware [open], Persist delivery attempts [open]
frontier 2: Implement lazy coalescing broker [open]
frontier 3: Expose delivery diagnostics [open]
frontier 4: Document and verify end to end [open]
frontier 5: omega [open] (omega)
```

### Node execution

- `urnx` `Define coalesced delivery contract`: claimed → closed; output: the
  ACTIVE Agent Mail spec defines a 30-second quiet window, 60-second hard cap,
  lazy provider activation, completion-gated cursors, and durable attempts.
- `dztu` `Persist delivery attempts`: claimed → closed; output: migration 0011,
  durable coalescing windows, exact in-flight batches, atomic mixed-source
  cursor completion, failure/restart recovery, and provider-failure-based
  offline retirement.
- `7ejy` `Make provider delivery completion-aware`: claimed → closed; output:
  Codex waits for the matching successful `turn/completed`; Claude waits for a
  successful streaming `result`; both use a configurable completion timeout.
- `u5ym` `Implement lazy coalescing broker`: claimed → closed; output: pending
  state precedes provider activation, one wake merges direct Mail and every
  joined Chat, addresses deliver concurrently, and the scheduler honors the
  durable deadline.
- `j1ox` `Expose delivery diagnostics`: claimed → closed; output:
  `address delivery-status` exposes coalescing/in-flight state, window, active
  attempt, provider-failure time, presence, retries, blocks, and cursor.
- `bahg` `Document and verify end to end`: claimed → closed; output: README,
  domain, backlog, spec, migration upgrade coverage, workspace tests, strict
  lint, formatting, build, and diff checks.
- `51ry` `omega`: claimed → closed; output: reliable coalesced agent delivery
  complete.

### Notes

- Graph `x7b`, seq `14`, topic `deviation`: the active session policy prohibited
  subagent delegation unless explicitly requested, so execution remained
  sequential while the Cog graph stayed authoritative.
- Graph `x7b`, seq `18`, topic `deviation`: post-completion review found one
  stale storage comment about offline retirement; the graph was reopened and
  the comment aligned with the implemented provider-failure-based lifecycle.

### Final status

- Status: `complete`

```text
graph reliable-coalesced-agent-delivery (frontiers)
frontier 0: Define coalesced delivery contract [done]
frontier 1: Make provider delivery completion-aware [done], Persist delivery attempts [done]
frontier 2: Implement lazy coalescing broker [done]
frontier 3: Expose delivery diagnostics [done]
frontier 4: Document and verify end to end [done]
frontier 5: omega [done] (omega)
```

## Built (with status)

- Added schema v11 durable delivery windows and provider attempts. Existing
  v10 direct-Mail cursors migrate unchanged.
- Added one address-wide 30–60 second coalescing window across direct Mail and
  joined Chats. Bulletins remain fetch-only.
- Made the broker genuinely lazy: idle addresses cause no provider ensure,
  launch, resume, presence, or model turn.
- Persisted exact batches before provider submission and advance all captured
  source cursors atomically only after provider completion.
- Made Codex and Claude drivers completion-aware and kept presence leased during
  long provider turns.
- Replaced fixed polling with global mutation wakeups plus the nearest durable
  coalescing/retry/retirement deadline. Different addresses deliver
  concurrently through the same broker wake.
- Expanded address delivery diagnostics and operator documentation.

## Open / unresolved

- The operator-owned `cogd` was not restarted or signaled. Migration 0011 and
  the new broker behavior become live on the next operator-managed restart.
- Provider protocol behavior is covered deterministically; a real Codex/Claude
  session smoke test requires that restart and suitable registered sessions.
- Delivery remains at least once: a crash after provider completion but before
  the atomic cursor commit can redeliver stable event ids.

## Decisions

- No ADR added. The settled operational contract is a focused revision of
  `spec-agent-mail`: communication entries are already the durable queue, so no
  separate offline queue exists.
- Provider completion, not request acceptance, is the cursor boundary.
- Presence is on demand and reflects a due delivery attempt, not an idle
  registered session or human read state.

## Verification status

- `cargo test --workspace` passes (241 tests total; all passed).
- `cargo clippy --workspace --all-targets -- -D warnings` passes.
- `cargo build --workspace` passes and updates workspace debug binaries.
- `cargo fmt --all -- --check` and `git diff --check` pass.
- Store tests verify upgrade preservation, coalescing deadlines, durable
  attempts, atomic direct-Mail/Chat cursor completion, failure recovery, and
  idle address lifecycle.
- Broker/API tests verify lazy idle behavior, mixed-source ordered batching,
  retry/block behavior, and diagnostic serialization.
- Codex/Claude unit tests verify the completion notification/result contracts.
- `scripts/check-cog-worklog.sh docs/worklog/2026-08-25-reliable-coalesced-agent-delivery.md`
  passes.

## Next

- Operator restarts `cogd`, confirms schema v11 through normal startup, and
  sends one addressed Mail or Chat entry to smoke-test a real completion-gated
  wake. No wake should occur for an address with no pending communication.
