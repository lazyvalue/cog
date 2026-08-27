# ADR-0011: Chats are distinct communication objects

**Status:** Accepted

A Chat is a dedicated append-only Cog Object, created at one or more Topic
Addresses, with mutable memberships and per-membership delivery cursors. It is
not a mode of Mail: Mail participants are immutable, Bulletins are fetch-only,
and changing either invariant would make their existing lifecycle and delivery
contracts conditional.
