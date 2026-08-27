# Domain

Cog orchestrates agent work as graphs of tasks, with durable records of how
execution deviates from the plan.

## Language

**Graph**:
A directed acyclic set of related nodes — one named body of work, with a single
omega node. Mutable.
_Avoid_: workflow, plan, DAG, epic

**Node**:
A single unit of work in a graph, carrying a name, content, an append-only log,
and a status.
_Avoid_: task, step, item, issue, ticket

**Name**:
A graph's, node's, mail's, chat's, or agent address's mandatory human-readable label,
for display and reference by people. Not interpreted by cog and distinct from
opaque content; not an identifier.
_Avoid_: title, handle, key

**Topic**:
A derived hierarchy used to group Topic Bindings. A Topic exists only while at
least one live binding uses its path; it has no independent metadata or lifecycle.
_Avoid_: folder, namespace, channel, Note Topic

**Topic Address**:
A globally unique installation-local address in the form
`topic/path::leaf-key`, resolving to one Graph, Bulletin, or Chat. Input may use
an optional `%` marker (`%topic/path::leaf-key`) to make the Cog locator visible;
the marker is not part of the canonical stored address.
Topic Addresses are distinct from Object IDs and human-readable Names.
_Avoid_: object id, name, URL, tag

**Topic Binding**:
The immutable association of a Topic Address with one Cog Object. It may be
tombstoned but never reassigned or reused; one object may have multiple bindings.
_Avoid_: reference, symlink, mutable alias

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

**Mail**:
A named installation-wide durable communication object with an immutable set of
participant agent addresses and append-only mail entries. It does not represent
work or affect graph readiness.
_Avoid_: message, task, note

**Bulletin**:
System-wide mail whose sole participant is its creator and which is discovered
through explicit bulletin reads rather than automatic delivery.
_Avoid_: broadcast, announcement, unaddressed mail

**Chat**:
A named installation-wide communication object with mutable Agent Address
memberships and append-only Chat Entries. Members may send and
receive new entries automatically; its archive is globally readable.
_Avoid_: stream, channel, bulletin, group mail, mailing list

**Chat Entry**:
An immutable authored addition to a Chat, carrying a globally ordered
communication event id, from Agent Address, opaque content, and object references.
_Avoid_: message, event, update, Mail Entry

**Chat Membership**:
The durable membership of one Agent Address in one Chat, including its
automatic-delivery cursor. Membership controls sending and delivery, not
archive readability.
_Avoid_: subscription, subscriber, participant, follower, presence

**Mail Entry**:
An immutable authored addition to mail, carrying a globally ordered event id,
from agent address, opaque content, and object references. Creating mail writes
its first entry; later replies, corrections, and status reports append entries.
_Avoid_: update, revision, comment

**Cog Object**:
An independently meaningful durable entity with a stored object id: a graph,
node, edge, log entry (including a note), mail, mail entry, chat, chat entry, or
agent address.
Embedded values and derived or operational facts are not objects.
_Avoid_: row, record, value

**Object ID**:
A Cog object's stable stored `HashId`, owned with the object by its domain table.
_Avoid_: row id, reference, global registry id

**Object Reference**:
An extensible typed `{kind, id}` pointer from one Cog object to another, using
the target's stable stored id. It has no dependency semantics or cycle check and
remains recorded when its target is later tombstoned or missing.
_Avoid_: edge, link, dependency

**Agent Address**:
A server-generated opaque installation-local identifier used to route mail to
one agent. Immutable and never reused; distinct from an actor and from any
transport or session locator, with no access-control guarantee.
_Avoid_: actor, endpoint, URL, username

**Address Directory**:
The installation-wide durable registry of valid agent addresses and their
display metadata, provider, and immutable local runtime identity. Address
lifecycle is durable and distinct from presence.
_Avoid_: presence, roster, contacts

**Presence**:
The on-demand reachability of a registered agent address: online while the
broker holds an unexpired lease for a due delivery attempt, offline otherwise.
Idle addresses are not probed merely to establish presence, and online does not
mean the model is currently generating.
_Avoid_: registration, activity, availability flag

**Delivery Cursor**:
The highest applicable communication event whose broker-owned provider turn
completed successfully for an Agent Address, owned either by its addressed-Mail
route or by one Chat Membership. A durable at-least-once processing checkpoint,
not read, unread, replay, or human acknowledgement state.
_Avoid_: read receipt, inbox position, bookmark

**Delivery Attempt**:
A durable exact provider batch recorded before submission, including its global
event range and the direct-Mail and Chat cursor advances it will atomically make
after provider completion. Failed and restart-abandoned attempts move no cursor.
_Avoid_: message, read receipt, provider request

**Installation Event**:
An immutable record that a durable Cog mutation committed, carrying one global
installation event id plus entity, graph, agent address, and Topic Address
invalidation metadata. It tells a client what to re-read; it is not replacement
state and is distinct from a Mail/Chat communication event.
_Avoid_: message, Mail Entry, owner log entry, state snapshot

**Installation Event Cursor**:
The highest Installation Event accepted by a consumer. It is consumer-owned and
used with recall or `Last-Event-ID` to resume the installation feed; Cog stores
no read/unread state for it.
_Avoid_: Delivery Cursor, owner log seq, acknowledgement

**Retired Address**:
An agent address that no longer accepts or receives new mail, reached explicitly
or through configured offline-grace retirement. Terminal and never reused;
historical mail and references retain it.
_Avoid_: deleted address, expired presence, offline address

**Broker**:
The provider-aware part of `cogd` that maps agent addresses to local Codex or
Claude runtimes, coalesces all pending Mail and Chat Entries for one address,
launches or resumes only when delivery is due, maintains presence during the
attempt, and waits for provider completion.
_Avoid_: adapter, gateway, agent

**Provider Driver**:
An embedded broker module implementing runtime registration, probing, launch,
delivery, and retirement for one agent provider. Not a separate process.
_Avoid_: adapter, plugin, provider service

**Runtime Binding**:
The immutable association of an agent address with one provider, provider
session identity, and working directory, whose supported input channel is
controlled exclusively by the broker. Resuming that session retains the
binding; replacing it requires a new agent address.
_Avoid_: address, process, endpoint

**Note**:
An operator-authored log entry on a graph or node, tagged with a **Note Topic** and
carrying opaque JSON. Its owner is the thing the note is about. Cog never
interprets the Note Topic or the data. Distinct from the system-generated log entries
a mutation writes.
_Avoid_: update, comment, annotation, message

**Note Topic**:
A configured operator-chosen label on a Note, the axis Notes are filtered and
grouped by. A cog installation may constrain writes to the exact set in its
nearest `.cog.config`; the label and note data remain opaque to cog.
_Avoid_: Topic, tag, channel, category, kind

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
