# Cog orchestration

Use Cog for multi-step work that benefits from explicit dependencies, parallel
workers, resumption, or a durable execution record. Small, single-step changes do
not need a graph.

- `/cog-plan <goal>` decomposes approved work and creates a Cog graph only after
  the user approves its nodes and edges.
- `/cog-execute <graph-id>` resumes and drives an existing graph to completion.
- Treat Cog as the source of truth for execution state. Re-read graph status,
  nodes, inputs, and notes instead of relying on conversation memory.
- Use actor `claude-code` for mutations so the log has stable attribution.
- Claim only ready nodes. Keep each claim alive with heartbeats, and release work
  that cannot continue.
- Close a node only after its acceptance criteria are verified. Attach a useful
  JSON output for successor nodes.
- Record deviations as node notes. Do not silently change a task's external
  contract or dependency structure.
- An empty ready set is not proof of completion; confirm with `cog graph status`.
- A graph completes only when its omega node is closed.

Cog requires a reachable `cogd`. If a command reports `no cog server`, surface
that prerequisite rather than fabricating progress.
