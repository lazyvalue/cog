# Cog orchestration

This is a Claude Code policy. Use Cog as the mandatory source of truth for every
non-trivial request to specify, plan, implement, or change product/process
behavior. Small, genuinely single-step edits do not need a graph. The user's
request authorizes the planning graph; ask again only when scope is ambiguous.

Before editing tracked files:

1. Confirm `cogd` is reachable.
2. Create or import a graph, using actor `claude-code`.
3. Show the graph id and `cog graph render <id> --frontiers` to the user.

Then claim each ready node before doing its work and close it only after
verification, attaching meaningful JSON output. Record cross-cutting decisions
and deviations as graph notes; use node notes for node-local facts. Update the
graph before performing newly discovered work.

- `/cog-plan <goal>` decomposes approved work and creates the Cog graph before
  implementation; request separate approval only when the plan changes scope.
- `/cog-execute <graph-id>` resumes and drives an existing graph to completion.
- Treat Cog as the source of truth for execution state. Re-read graph status,
  nodes, inputs, and notes instead of relying on conversation memory.
- Use actor `claude-code` for mutations so the log has stable attribution.
- Claim only ready nodes. Keep each claim alive with heartbeats, and release work
  that cannot continue.
- Close a node only after its acceptance criteria are verified. Attach a useful
  JSON output for successor nodes.
- Record graph-wide deviations and decisions as graph notes, and local deviations
  as node notes. Do not silently change an external contract or dependency.
- An empty ready set is not proof of completion; confirm with `cog graph status`.
- A graph completes only when omega is closed. The handoff includes the graph id,
  complete status, and final frontier render.

Claude's TodoWrite or prose plan may supplement Cog but cannot substitute for it.
Never reconstruct a graph after implementation to simulate compliance.

Cog requires a reachable `cogd`. If it is unavailable, stop before tracked-file
edits and surface that prerequisite rather than fabricating progress. The user
may explicitly opt out for a particular request.
