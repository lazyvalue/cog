# Domain

Cog orchestrates agent work as graphs of tasks, with durable records of how
execution deviates from the plan.

## Language

**Graph**:
A directed acyclic set of related nodes — one body of work, with a single
terminal node. Mutable.
_Avoid_: workflow, plan, DAG, epic

**Node**:
A single unit of work in a graph, carrying content, an append-only log, and a
status.
_Avoid_: task, step, item, issue, ticket

**Edge**:
A directional dependency from one node to another. Untyped.
_Avoid_: link, arrow, relation, connection

**Terminal node**:
The single node through which a graph completes.
_Avoid_: sink, end node, final node

**Reachable**:
The state of a node when every node pointing to it is closed.
_Avoid_: ready, unblocked, available
