# Domain

Cog orchestrates agent work as graphs of tasks, with durable records of how
execution deviates from the plan.

## Language

**Graph**:
A directed acyclic set of related nodes — one body of work, with a single
omega node. Mutable.
_Avoid_: workflow, plan, DAG, epic

**Node**:
A single unit of work in a graph, carrying a name, content, an append-only log,
and a status.
_Avoid_: task, step, item, issue, ticket

**Name**:
A node's mandatory human-readable label, for display and reference by people. Not
interpreted by cog and distinct from opaque content; not an identifier.
_Avoid_: title, handle, key

**Lease**:
The expiry on a claim. A claimed node whose lease passes without a heartbeat is
reclaimed to open, so a dead worker never holds a node forever.
_Avoid_: lock, timeout, ttl

**Edge**:
A directional dependency from one node to another. Untyped.
_Avoid_: link, arrow, relation, connection

**Output**:
A node's result, attached as opaque JSON when it closes. Read by successors as
their inputs; cog never interprets it. Distinct from content (the node's input).
_Avoid_: result, value, return

**Inputs**:
The outputs of a node's predecessors, gathered by following its incoming edges.
_Avoid_: dependencies, args, upstream

**Note**:
An operator-authored log entry on a graph or node, tagged with a **topic** and
carrying opaque JSON. Its owner is the thing the note is about. Cog never
interprets the topic or the data. Distinct from the system-generated log entries
a mutation writes.
_Avoid_: update, comment, annotation, message

**Topic**:
A free-form operator-chosen label on a note, the axis notes are filtered and
grouped by. Opaque to cog.
_Avoid_: tag, channel, category, kind

**Omega node**:
The single sink node a graph completes by closing. Constructed automatically
with the graph; may carry operator-specified content. Has no outgoing edges.
_Avoid_: terminal node, sink, end node, final node

**Status type**:
One of three classes a node's status belongs to — open, claimed, or closed.
Readiness and completion are defined on the type, not the specific status.
_Avoid_: state, phase, stage

**Status**:
The named lifecycle value a node holds; it inhabits one status type. For example,
done and failed are closed statuses.
_Avoid_: state, resolution

**Reachable**:
The state of a node when every node pointing to it is closed. A necessary but not
sufficient condition for readiness.
_Avoid_: unblocked, available

**Ready**:
The state of a node that can be claimed now — reachable, open, and not an island.
The set of ready nodes is the parallelizable frontier.
_Avoid_: runnable, actionable, eligible

**Island**:
A node with no directed path to the omega node. Permitted to exist, but never
ready and so never executed, until an edge connects it.
_Avoid_: orphan, dead, dangling, disconnected

**Ready Set Zero**:
The derived graph status when the omega node is open and no node is ready —
every workable node is currently claimed.
_Avoid_: saturated, blocked, stuck, deadlocked

**Complete**:
The derived graph status when the omega node is closed. A graph-level term,
distinct from a node being closed.
_Avoid_: closed, done, finished

**Sealed**:
An operator-set lock that rejects all mutation of a graph. Reversible by the
operator and orthogonal to the derived status.
_Avoid_: frozen, locked, archived

**Prototype**:
A graph marked as a reusable workflow. Only a prototype can be cloned into other
graphs to seed them. The marker is an operator-set flag, orthogonal to sealed.
_Avoid_: template, formula, blueprint

**Clone**:
Copy a source graph's nodes — all but its omega — and the edges among them into a
target graph as fresh nodes, to be wired in.
_Avoid_: instantiate, import, fork, duplicate

**Actor**:
The identity attributed to a mutation — its creator and the author of its log
entries. Sent implicitly from the client to the server.
_Avoid_: user, author, principal
