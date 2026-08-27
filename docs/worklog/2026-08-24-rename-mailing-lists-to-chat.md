# Worklog: Rename Mailing Lists to Chat

**Date:** 2026-08-24
**Branches touched:** main (`0157045`)

## Cog execution evidence

- Graph id: `87d`

### Initial render

```text
graph rename-mailing-lists-to-chat (frontiers)
frontier 0: Rename core Chat domain contracts [open]
frontier 1: Migrate durable storage to Chat [open]
frontier 2: Expose Chat HTTP and broker semantics [open]
frontier 3: Add chat-native CLI surface [open]
frontier 4: Rename specs domain and README [open]
frontier 5: Verify Chat rename end to end [open]
frontier 6: omega [open] (omega)
```

### Node execution

- `5lp5` `Rename core Chat domain contracts`: claimed → closed; output: core
  types, Topic target/source/cursor kinds, wire values, and ID domains use Chat.
- `pdl0` `Migrate durable storage to Chat`: claimed → closed; output: schema v9
  and store APIs preserve v8 IDs, event IDs, memberships, bindings, references,
  and blocked-delivery state.
- `7886` `Expose Chat HTTP and broker semantics`: claimed → closed; output:
  Chat create/join/leave/send/get/members/history routes and broker sources pass.
- `ffg3` `Add chat-native CLI surface`: claimed → closed; output: address-first
  `cog chat create`, all Chat commands, and `topic bind --chat` pass.
- `gy7j` `Rename specs domain and README`: claimed → closed; output: canonical
  domain, ACTIVE spec, ADR-0011, README, and backlog use Chat terminology.
- `k77r` `Verify Chat rename end to end`: claimed → closed; output: workspace
  tests, strict lint, formatting, diff check, help output, migration regression,
  and terminology audit pass; shared release binaries installed.
- `21po` `omega`: claimed → closed; output: Chat rename complete end to end.

### Notes

- Graph `87d`, seq `12`, topic `deviation`: no subagents were used because the
  active session policy prohibited delegation unless explicitly requested;
  execution remained sequential on the Cog graph.

### Final status

- Status: `complete`

```text
graph rename-mailing-lists-to-chat (frontiers)
frontier 0: Rename core Chat domain contracts [done]
frontier 1: Migrate durable storage to Chat [done]
frontier 2: Expose Chat HTTP and broker semantics [done]
frontier 3: Add chat-native CLI surface [done]
frontier 4: Rename specs domain and README [done]
frontier 5: Verify Chat rename end to end [done]
frontier 6: omega [done] (omega)
```

## Built (with status)

- Renamed the shared communication object and all current-facing contracts from
  Mailing List to Chat across core, storage, HTTP, broker, CLI, and docs.
- Added forward migration `0009_chat_rename.sql`; a v8 fixture proves the rename
  preserves durable identity, ordering, membership, binding, reference, and
  delivery-block facts.
- Added `cog chat create <topic-address> --from <address>`, with optional Name
  and repeatable additional addresses, plus join/leave/members/send/get/history.
- Installed release `cog` and `cogd` binaries in `/Users/scott/.cargo/bin`.
- Verified with `cargo fmt --all --check`, strict workspace clippy,
  `cargo test --workspace`, `git diff --check`, CLI help inspection, and a
  repository-wide terminology audit.

## Open / unresolved

- The operator-owned running `cogd` was not restarted or signaled. It will load
  schema v9 and the new Chat routes on its next operator-managed restart.

## Decisions

- ADR-0011: Chats are distinct communication objects — retained the independent
  append-only object model, mutable memberships, and per-membership cursors.
- Chat creation requires at least one Topic Address; the CLI takes the primary
  address positionally and defaults the display Name from its leaf key.

## Verification status

- All implemented behavior is verified locally; live-server Chat commands await
  the next operator restart because the running process still serves schema v8.
- `scripts/check-cog-worklog.sh docs/worklog/2026-08-24-rename-mailing-lists-to-chat.md`
  passes.

## Next

- Operator restarts `cogd` when ready, then smoke-test `cog chat create`, `join`,
  `send`, and `history` against the migrated installation.
