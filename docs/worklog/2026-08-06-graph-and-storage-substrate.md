# Worklog: graph & storage substrate

**Date:** 2026-08-06
**Branches touched:** main (dfffd06)

## Built (with status)

- **Methodology skills** — reworked `/spec` into a round-based interview + inline
  `DOMAIN.md` glossary + light ADRs; dropped the heavy `/decision` skill
  (55373ca). Added `/implement` (7ab2443), then clarified that boundary/contract
  tests precede the build loop (b7b3de2).
- **Specs** — `spec-graph` and `spec-storage`, both now `ACTIVE` (1805eef,
  0cff25e). ADR-0001…0005 recorded.
- **`cog-core`** (763e3a5) — reconciled to spec-graph: `HashId` beads-derivation
  (base36, adaptive length, node/graph domain-separation tag), typed `Status`/
  `StatusType`, logical domain records. 9 tests. Sub-agent review: clean.
- **`cog-store`** — schema + migrations + recursive-CTE derivation views
  (252b33f); full transactional mutation + read API (a4565eb) with `BEGIN
  IMMEDIATE`, CAS claims, cycle-check-on-insert. Sub-agent review found 4
  concurrency/atomicity issues, all fixed.
- **Test gaps closed** (dfffd06) — multi-connection concurrency, forced id
  nonce-collision, and proptest property tests. 23 `cog-store` tests total.

Whole workspace: `cargo test` green (~34 tests), 0 warnings.

## Open / unresolved

- `spec-cli` interview **in progress** — Round 1 asked, awaiting answers. See
  backlog.
- `cog-cli` is still the scaffold `hash-id` demo; not reconciled to the store API.
- Server transport and prototypes deferred; id human-facing prefix empty.

## Decisions

- ADR-0001 omega gates execution · 0002 single deviation timeline · 0003 derived
  state never stored · 0004 derivation lives in SQL · 0005 derivation as views,
  not a cache.

## Verification status

- **Verified:** `cog-core` (9) and `cog-store` (23) by test. Derivation views
  checked by property tests + review. Concurrency checked by a test racing 8
  threads with separate `Connection`s on one shared WAL file — no leaked
  `SQLITE_BUSY`, exactly one claim wins.
- **Assumed / not verified:** true multi-*process* concurrency (the test uses
  threads with separate connections, close but not separate OS processes). The
  CLI and server are unbuilt. `spec-cli` is unwritten.

## Next

- Finish the `spec-cli` interview, write `spec-cli.md`, then `/implement` it
  (reconciling the `cog-cli` scaffold).
- Consider a server spec after the CLI proves the store API.
