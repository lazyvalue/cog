# Agent compatibility bridge

The canonical repository instructions live in [CLAUDE.md](CLAUDE.md), because
this project and its reusable orchestration assets target Claude Code. Every
agent operating in this repository must read and follow `CLAUDE.md` in full.

In particular, its **Mandatory Cog self-hosting** policy applies to non-trivial
feature and process changes: create and show a real Cog graph before tracked-file
edits, execute by claiming and closing nodes, record deviations, verify the
worklog, and finish with a complete graph. Host-native plan tools cannot replace
Cog. If Cog is unavailable, stop unless the user explicitly opts out.

Do not duplicate or independently evolve that policy here. `CLAUDE.md` is the
single source of truth; this file exists only for tools that discover
`AGENTS.md` instead of Claude Code instructions.
