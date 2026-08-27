# Worklog: configurable valid note topics

**Date:** 2026-08-12
**Branches touched:** current branch

## Cog execution evidence

- Graph id: `ix2`

### Initial render

```text
graph configure-valid-note-topics (frontiers)
frontier 0: specify-topic-allowlist-contract [open]
frontier 1: implement-config-and-enforcement [open]
frontier 2: test-topic-policy [open]
frontier 3: document-and-verify-feature [open]
frontier 4: omega [open] (omega)
```

### Node execution

- `e88` `specify-topic-allowlist-contract`: claimed → closed; output records the
  authoritative-store, unrestricted-fallback, legacy-read, exact-match, and
  restart contracts.
- `vju` `implement-config-and-enforcement`: claimed → closed; output records the
  server config loader, store policy, and nine repository defaults.
- `dgk` `test-topic-policy`: claimed → closed; output records parser, store,
  server HTTP, client compatibility, and legacy-history coverage.
- `dc4e` `document-and-verify-feature`: claimed → closed; output records README,
  spec, worklog, full-suite, and live-policy verification.
- `lmb` `omega`: claimed → closed; output records the shipped outcome.

### Notes

- Graph, seq `2`, topic `decision`: `.cog.config` is shared process
  configuration; `cogd` passes its allowlist into the store, missing policy is
  unrestricted, and existing history is never revalidated.

### Final status

- Status: `complete`

```text
graph configure-valid-note-topics (frontiers)
frontier 0: specify-topic-allowlist-contract [done]
frontier 1: implement-config-and-enforcement [done]
frontier 2: test-topic-policy [done]
frontier 3: document-and-verify-feature [done]
frontier 4: omega [done] (omega)
```

## Built (with status)

- `.cog.config` now contains the nine canonical valid note topics.
- `cogd` discovers the nearest config at startup and applies the optional topic
  allowlist to both graph- and node-owned writes through the store.
- Missing policy remains unrestricted; an empty configured set denies all note
  writes; invalid and duplicate config values fail startup.
- Historical notes remain readable even when their topic is not in the current
  allowlist.
- README, domain language, feature specs, and backlog reflect the feature.

## Open / unresolved

- None.

## Decisions

- Enforce in the store configured by `cogd`, so direct HTTP callers cannot bypass
  the policy and unconfigured library callers retain backwards compatibility.
- Keep matching exact and case-sensitive; put finer dimensions in note data.

## Verification status

- Focused config, store, server HTTP, client compatibility, and core tests pass.
- `cargo test --workspace` passes.
- The republished daemon accepts `decision` and rejects an unconfigured topic
  with `invalid_topic`; old notes remain readable.
- `scripts/check-cog-worklog.sh docs/worklog/2026-08-12-configurable-note-topics.md`
  passes.
- `git diff --check` passes.

## Next

- None.
