//! Mutations. Each is one transaction that writes the base-fact change and
//! appends its log entry(ies). Structural changes log to the graph; status
//! transitions and content edits log to both the node and the graph
//! (spec-storage, ADR-0002).

use std::collections::HashMap;

use cog_core::{Graph, HashId, LogEntry, Node, Status, StatusType, TopicAddress, TopicTargetKind};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

use crate::alloc::{
    alloc_edge_id, alloc_graph_id, alloc_node_id, append_log, ensure_node_in_graph,
    ensure_not_sealed, graph_of_node, now_ns,
};
use crate::topics::insert_topic_binding;
use crate::{Error, Result, Store};

/// Default claim lease: a claimed node not heartbeat within this window is
/// eligible for reclaim (spec-ops). Per-claim TTL is a future extension.
const LEASE_TTL_NS: i64 = 60_000_000_000; // 60s

impl Store {
    /// Create a graph and its omega node. The omega node starts `open` with the
    /// given content (default `{}` when `None`).
    pub fn create_graph(
        &mut self,
        actor: &str,
        name: &str,
        description: &str,
        omega_content: Option<&Value>,
    ) -> Result<Graph> {
        self.create_graph_with_topics(actor, name, description, omega_content, &[])
    }

    pub fn create_graph_with_topics(
        &mut self,
        actor: &str,
        name: &str,
        description: &str,
        omega_content: Option<&Value>,
        topics: &[TopicAddress],
    ) -> Result<Graph> {
        let at = now_ns();
        let omega_str = match omega_content {
            Some(v) => serde_json::to_string(v)?,
            None => "{}".to_string(),
        };
        let tx = self.write_tx()?;
        let gid = alloc_graph_id(&tx, name, description, at)?;
        let oid = alloc_node_id(&tx, &omega_str, actor, at)?;
        tx.execute(
            "INSERT INTO graphs(id, name, description, omega_node_id, sealed, created_at)
             VALUES (?1, ?2, ?3, ?4, 0, ?5)",
            params![gid.as_str(), name, description, oid.as_str(), at],
        )?;
        tx.execute(
            "INSERT INTO nodes(id, graph_id, name, content, status, tombstoned, created_at)
             VALUES (?1, ?2, 'omega', ?3, 'open', 0, ?4)",
            params![oid.as_str(), gid.as_str(), omega_str, at],
        )?;
        append_log(
            &tx,
            "graph",
            gid.as_str(),
            at,
            actor,
            "graph_created",
            None,
            &json!({}),
        )?;
        append_log(
            &tx,
            "graph",
            gid.as_str(),
            at,
            actor,
            "node_added",
            None,
            &json!({"node": oid.as_str(), "omega": true}),
        )?;
        for address in topics {
            insert_topic_binding(&tx, actor, address, TopicTargetKind::Graph, &gid, at)?;
        }
        tx.commit()?;
        Ok(Graph {
            id: gid,
            name: name.to_string(),
            description: description.to_string(),
            omega: oid,
            sealed: false,
            prototype: false,
        })
    }

    /// Edit a graph's name and/or description. `None` leaves a field unchanged, so
    /// a partial edit is possible.
    pub fn edit_graph(
        &mut self,
        actor: &str,
        graph: &HashId,
        name: Option<&str>,
        description: Option<&str>,
    ) -> Result<()> {
        let at = now_ns();
        let tx = self.write_tx()?;
        ensure_not_sealed(&tx, graph.as_str())?;
        tx.execute(
            "UPDATE graphs SET name = COALESCE(?2, name), description = COALESCE(?3, description)
             WHERE id = ?1",
            params![graph.as_str(), name, description],
        )?;
        append_log(
            &tx,
            "graph",
            graph.as_str(),
            at,
            actor,
            "graph_edited",
            None,
            &json!({}),
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Seal a graph (operator lock). Exempt from the sealed guard; idempotent.
    pub fn seal(&mut self, actor: &str, graph: &HashId) -> Result<()> {
        self.set_sealed(actor, graph, true, "sealed")
    }

    /// Unseal a graph. Exempt from the sealed guard.
    pub fn unseal(&mut self, actor: &str, graph: &HashId) -> Result<()> {
        self.set_sealed(actor, graph, false, "unsealed")
    }

    fn set_sealed(&mut self, actor: &str, graph: &HashId, sealed: bool, kind: &str) -> Result<()> {
        let at = now_ns();
        let tx = self.write_tx()?;
        let n = tx.execute(
            "UPDATE graphs SET sealed = ?2 WHERE id = ?1",
            params![graph.as_str(), sealed as i64],
        )?;
        if n == 0 {
            return Err(Error::NotFound("graph"));
        }
        append_log(
            &tx,
            "graph",
            graph.as_str(),
            at,
            actor,
            kind,
            None,
            &json!({}),
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Mark a graph as a prototype (clonable). Exempt from the sealed guard, so a
    /// sealed graph can be made a prototype (spec-prototypes).
    pub fn mark_prototype(&mut self, actor: &str, graph: &HashId) -> Result<()> {
        self.set_prototype(actor, graph, true, "prototype")
    }

    /// Clear a graph's prototype flag. Exempt from the sealed guard.
    pub fn unmark_prototype(&mut self, actor: &str, graph: &HashId) -> Result<()> {
        self.set_prototype(actor, graph, false, "unprototype")
    }

    fn set_prototype(
        &mut self,
        actor: &str,
        graph: &HashId,
        prototype: bool,
        kind: &str,
    ) -> Result<()> {
        let at = now_ns();
        let tx = self.write_tx()?;
        let n = tx.execute(
            "UPDATE graphs SET prototype = ?2 WHERE id = ?1",
            params![graph.as_str(), prototype as i64],
        )?;
        if n == 0 {
            return Err(Error::NotFound("graph"));
        }
        append_log(
            &tx,
            "graph",
            graph.as_str(),
            at,
            actor,
            kind,
            None,
            &json!({}),
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Clone a prototype's non-omega nodes and internal edges into an unsealed
    /// target as fresh `open` nodes (spec-prototypes). Returns the source→new id
    /// mapping. The cloned sinks are islands until wired to the target omega by
    /// ordinary edge mutations. One `clone` graph-log event is appended to the
    /// target — the sole multi-structural log entry (ADR-0002 exception).
    pub fn clone(
        &mut self,
        actor: &str,
        source: &HashId,
        target: &HashId,
    ) -> Result<Vec<(HashId, HashId)>> {
        let at = now_ns();
        let tx = self.write_tx()?;

        // Source must exist and be a prototype.
        let source_prototype: Option<i64> = tx
            .query_row(
                "SELECT prototype FROM graphs WHERE id = ?1",
                params![source.as_str()],
                |r| r.get(0),
            )
            .optional()?;
        match source_prototype {
            None => return Err(Error::NotFound("graph")),
            Some(0) => return Err(Error::Conflict("source is not a prototype")),
            Some(_) => {}
        }

        // Target must exist and not be sealed.
        ensure_not_sealed(&tx, target.as_str())?;

        if source == target {
            return Err(Error::Conflict("cannot clone a graph into itself"));
        }

        let source_omega: String = tx.query_row(
            "SELECT omega_node_id FROM graphs WHERE id = ?1",
            params![source.as_str()],
            |r| r.get(0),
        )?;
        let _target_omega: String = tx.query_row(
            "SELECT omega_node_id FROM graphs WHERE id = ?1",
            params![target.as_str()],
            |r| r.get(0),
        )?;

        // Copy the source's live, non-omega nodes as fresh open nodes. No
        // per-node log event: the single clone event below carries the mapping.
        let source_nodes: Vec<(String, String, String)> = {
            let mut stmt = tx.prepare(
                "SELECT id, name, content FROM nodes
                 WHERE graph_id = ?1 AND tombstoned = 0 AND id <> ?2",
            )?;
            let rows = stmt.query_map(params![source.as_str(), source_omega], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };

        let mut mapping: Vec<(HashId, HashId)> = Vec::with_capacity(source_nodes.len());
        for (src_id, name, content) in source_nodes {
            let new_id = alloc_node_id(&tx, &content, actor, now_ns())?;
            tx.execute(
                "INSERT INTO nodes(id, graph_id, name, content, status, tombstoned, created_at)
                 VALUES (?1, ?2, ?3, ?4, 'open', 0, ?5)",
                params![new_id.as_str(), target.as_str(), name, content, at],
            )?;
            mapping.push((HashId::from_stored(src_id), new_id));
        }

        // Insert the internal edges directly between the fresh nodes, skipping the
        // cycle check and omega-outgoing guard: the copied subgraph is acyclic by
        // construction (spec-prototypes).
        let id_map: std::collections::HashMap<&str, &str> = mapping
            .iter()
            .map(|(s, n)| (s.as_str(), n.as_str()))
            .collect();
        let source_edges: Vec<(String, String)> = {
            let mut stmt = tx.prepare(
                "SELECT from_id, to_id FROM edges
                 WHERE graph_id = ?1 AND tombstoned = 0 AND from_id <> ?2 AND to_id <> ?2",
            )?;
            let rows = stmt.query_map(params![source.as_str(), source_omega], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        for (from_id, to_id) in &source_edges {
            if let (Some(&new_from), Some(&new_to)) =
                (id_map.get(from_id.as_str()), id_map.get(to_id.as_str()))
            {
                let edge_id = alloc_edge_id(&tx, target.as_str(), new_from, new_to)?;
                tx.execute(
                    "INSERT INTO edges(graph_id, from_id, to_id, tombstoned, id) VALUES (?1, ?2, ?3, 0, ?4)",
                    params![target.as_str(), new_from, new_to, edge_id.as_str()],
                )?;
            }
        }

        // One graph-log event on the target, carrying the source→new id mapping.
        let mut mapping_data = serde_json::Map::new();
        for (src_id, new_id) in &mapping {
            mapping_data.insert(src_id.as_str().to_string(), Value::from(new_id.as_str()));
        }
        append_log(
            &tx,
            "graph",
            target.as_str(),
            at,
            actor,
            "clone",
            None,
            &json!({
                "source": source.as_str(),
                "mapping": Value::Object(mapping_data),
            }),
        )?;
        tx.commit()?;
        Ok(mapping)
    }

    /// Add a node to a graph. Starts `open`.
    pub fn add_node(
        &mut self,
        actor: &str,
        graph: &HashId,
        name: &str,
        content: &Value,
    ) -> Result<Node> {
        let at = now_ns();
        let content_str = serde_json::to_string(content)?;
        let tx = self.write_tx()?;
        ensure_not_sealed(&tx, graph.as_str())?;
        let nid = alloc_node_id(&tx, &content_str, actor, at)?;
        tx.execute(
            "INSERT INTO nodes(id, graph_id, name, content, status, tombstoned, created_at)
             VALUES (?1, ?2, ?3, ?4, 'open', 0, ?5)",
            params![nid.as_str(), graph.as_str(), name, content_str, at],
        )?;
        append_log(
            &tx,
            "graph",
            graph.as_str(),
            at,
            actor,
            "node_added",
            None,
            &json!({"node": nid.as_str()}),
        )?;
        tx.commit()?;
        Ok(Node {
            id: nid,
            name: name.to_string(),
            content: content.clone(),
            status: Status::Open,
            lease_expires_at: None,
            output: None,
        })
    }

    /// Replace a node's content.
    pub fn edit_content(&mut self, actor: &str, node: &HashId, content: &Value) -> Result<()> {
        let at = now_ns();
        let content_str = serde_json::to_string(content)?;
        let tx = self.write_tx()?;
        let gid = graph_of_node(&tx, node)?;
        ensure_not_sealed(&tx, gid.as_str())?;
        let n = tx.execute(
            "UPDATE nodes SET content = ?2 WHERE id = ?1 AND tombstoned = 0",
            params![node.as_str(), content_str],
        )?;
        if n == 0 {
            return Err(Error::NotFound("node"));
        }
        append_log(
            &tx,
            "node",
            node.as_str(),
            at,
            actor,
            "content_edited",
            None,
            &json!({}),
        )?;
        append_log(
            &tx,
            "graph",
            gid.as_str(),
            at,
            actor,
            "content_edited",
            None,
            &json!({"node": node.as_str()}),
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Tombstone a node. Blocked while claimed; the omega node cannot be removed.
    pub fn tombstone_node(&mut self, actor: &str, node: &HashId) -> Result<()> {
        let at = now_ns();
        let tx = self.write_tx()?;
        let gid = graph_of_node(&tx, node)?;
        ensure_not_sealed(&tx, gid.as_str())?;

        let omega: String = tx.query_row(
            "SELECT omega_node_id FROM graphs WHERE id = ?1",
            params![gid.as_str()],
            |r| r.get(0),
        )?;
        if node.as_str() == omega {
            return Err(Error::Conflict("the omega node cannot be removed"));
        }

        let status = node_status(&tx, node)?.ok_or(Error::NotFound("node"))?;
        if status.status_type() == StatusType::Claimed {
            return Err(Error::ClaimedRemoval);
        }

        // The status predicate makes the claimed guard a compare-and-swap, not a
        // read-then-write; the pre-check above only supplies the clearer error.
        tx.execute(
            "UPDATE nodes SET tombstoned = 1 WHERE id = ?1 AND tombstoned = 0
             AND status IN (SELECT name FROM statuses WHERE type <> 'claimed')",
            params![node.as_str()],
        )?;
        append_log(
            &tx,
            "graph",
            gid.as_str(),
            at,
            actor,
            "node_removed",
            None,
            &json!({"node": node.as_str()}),
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Add a directional edge `from → to`. Rejected if it would create a cycle,
    /// if `from` is the omega node, or if the endpoints are in another graph.
    pub fn add_edge(
        &mut self,
        actor: &str,
        graph: &HashId,
        from: &HashId,
        to: &HashId,
    ) -> Result<()> {
        let at = now_ns();
        let tx = self.write_tx()?;
        ensure_not_sealed(&tx, graph.as_str())?;
        ensure_node_in_graph(&tx, from, graph)?;
        ensure_node_in_graph(&tx, to, graph)?;

        let omega: String = tx.query_row(
            "SELECT omega_node_id FROM graphs WHERE id = ?1",
            params![graph.as_str()],
            |r| r.get(0),
        )?;
        insert_edge(&tx, graph, from, to, &omega)?;
        append_log(
            &tx,
            "graph",
            graph.as_str(),
            at,
            actor,
            "edge_added",
            None,
            &json!({"from": from.as_str(), "to": to.as_str()}),
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Tombstone an edge.
    pub fn tombstone_edge(
        &mut self,
        actor: &str,
        graph: &HashId,
        from: &HashId,
        to: &HashId,
    ) -> Result<()> {
        let at = now_ns();
        let tx = self.write_tx()?;
        ensure_not_sealed(&tx, graph.as_str())?;
        let n = tx.execute(
            "UPDATE edges SET tombstoned = 1
             WHERE graph_id = ?1 AND from_id = ?2 AND to_id = ?3 AND tombstoned = 0",
            params![graph.as_str(), from.as_str(), to.as_str()],
        )?;
        if n == 0 {
            return Err(Error::NotFound("edge"));
        }
        append_log(
            &tx,
            "graph",
            graph.as_str(),
            at,
            actor,
            "edge_removed",
            None,
            &json!({"from": from.as_str(), "to": to.as_str()}),
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Claim an `open` node. Fails if it is not currently open (compare-and-swap).
    /// The claim carries a fresh lease `now + LEASE_TTL_NS` (spec-ops).
    pub fn claim(&mut self, actor: &str, node: &HashId) -> Result<()> {
        let lease = now_ns() + LEASE_TTL_NS;
        self.transition(actor, node, "'open'", Status::Claimed, Some(lease), None)
    }

    /// Atomically claim one **ready** node of `graph` and return it, the natural
    /// work-dispatch primitive (spec-ergonomics). The choice is deterministic —
    /// the smallest-id ready node — and `None` means nothing is ready. The
    /// select and the `open→claimed` compare-and-swap share one transaction, so
    /// it is race-free under the single writer.
    pub fn claim_next(&mut self, actor: &str, graph: &HashId) -> Result<Option<Node>> {
        let at = now_ns();
        let lease = at + LEASE_TTL_NS;
        let tx = self.write_tx()?;
        ensure_not_sealed(&tx, graph.as_str())?;

        // Reclaim any expired claims first so a dead worker's node re-enters the
        // ready set and can be handed out in this same call (spec-ops).
        reclaim_expired_in(&tx, actor, graph, at)?;

        let node: Option<String> = tx
            .query_row(
                "SELECT node_id FROM ready_nodes WHERE graph_id = ?1 ORDER BY node_id LIMIT 1",
                params![graph.as_str()],
                |r| r.get(0),
            )
            .optional()?;
        let node = match node {
            None => return Ok(None),
            Some(id) => id,
        };

        // The same open→claimed compare-and-swap and status_changed logs `claim`
        // writes, inlined so the select and claim stay in one transaction. The
        // claim carries a fresh lease.
        let n = tx.execute(
            "UPDATE nodes SET status = 'claimed', lease_expires_at = ?2 WHERE id = ?1
             AND tombstoned = 0 AND status IN (SELECT name FROM statuses WHERE type = 'open')",
            params![node, lease],
        )?;
        if n == 0 {
            return Err(Error::Conflict("status precondition not met"));
        }
        let to = Status::Claimed.as_str();
        append_log(
            &tx,
            "node",
            &node,
            at,
            actor,
            "status_changed",
            None,
            &json!({"to": to}),
        )?;
        append_log(
            &tx,
            "graph",
            graph.as_str(),
            at,
            actor,
            "status_changed",
            None,
            &json!({"node": node, "to": to}),
        )?;

        let (name, content) = tx.query_row(
            "SELECT name, content FROM nodes WHERE id = ?1",
            params![node],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )?;
        tx.commit()?;
        Ok(Some(Node {
            id: HashId::from_stored(node),
            name,
            content: serde_json::from_str(&content)?,
            status: Status::Claimed,
            lease_expires_at: Some(lease),
            output: None,
        }))
    }

    /// Create a whole graph — its omega, every named node, then every edge — in
    /// one transaction (spec-ergonomics). `nodes` is `(name, content)`; `edges`
    /// is `(from_name, to_name)`, resolved through a name→id map seeded with the
    /// reserved name `"omega"`. Node names must be unique within the import;
    /// edges are inserted through the normal cycle-checked path. Returns the
    /// graph and the name→id map (including `"omega"`). All-or-nothing.
    pub fn import_graph(
        &mut self,
        actor: &str,
        name: &str,
        description: &str,
        omega_content: Option<&Value>,
        nodes: &[(String, Value)],
        edges: &[(String, String)],
    ) -> Result<(Graph, Vec<(String, HashId)>)> {
        self.import_graph_with_topics(actor, name, description, omega_content, nodes, edges, &[])
    }

    #[allow(clippy::too_many_arguments)]
    pub fn import_graph_with_topics(
        &mut self,
        actor: &str,
        name: &str,
        description: &str,
        omega_content: Option<&Value>,
        nodes: &[(String, Value)],
        edges: &[(String, String)],
        topics: &[TopicAddress],
    ) -> Result<(Graph, Vec<(String, HashId)>)> {
        let at = now_ns();
        let omega_str = match omega_content {
            Some(v) => serde_json::to_string(v)?,
            None => "{}".to_string(),
        };
        let tx = self.write_tx()?;
        let gid = alloc_graph_id(&tx, name, description, at)?;
        let oid = alloc_node_id(&tx, &omega_str, actor, at)?;
        tx.execute(
            "INSERT INTO graphs(id, name, description, omega_node_id, sealed, created_at)
             VALUES (?1, ?2, ?3, ?4, 0, ?5)",
            params![gid.as_str(), name, description, oid.as_str(), at],
        )?;
        tx.execute(
            "INSERT INTO nodes(id, graph_id, name, content, status, tombstoned, created_at)
             VALUES (?1, ?2, 'omega', ?3, 'open', 0, ?4)",
            params![oid.as_str(), gid.as_str(), omega_str, at],
        )?;

        // name→id, seeded with the reserved omega name so edges may target it.
        let mut index: HashMap<String, HashId> = HashMap::new();
        index.insert("omega".to_string(), oid.clone());
        let mut ids: Vec<(String, HashId)> = vec![("omega".to_string(), oid.clone())];

        for (nname, content) in nodes {
            if index.contains_key(nname) {
                return Err(Error::Conflict("duplicate node name in import"));
            }
            let content_str = serde_json::to_string(content)?;
            let nid = alloc_node_id(&tx, &content_str, actor, now_ns())?;
            tx.execute(
                "INSERT INTO nodes(id, graph_id, name, content, status, tombstoned, created_at)
                 VALUES (?1, ?2, ?3, ?4, 'open', 0, ?5)",
                params![nid.as_str(), gid.as_str(), nname, content_str, at],
            )?;
            index.insert(nname.clone(), nid.clone());
            ids.push((nname.clone(), nid));
        }

        for (from_name, to_name) in edges {
            let from = index
                .get(from_name)
                .ok_or(Error::Conflict("edge references unknown node"))?;
            let to = index
                .get(to_name)
                .ok_or(Error::Conflict("edge references unknown node"))?;
            insert_edge(&tx, &gid, from, to, oid.as_str())?;
        }

        // One graph-log event carries the whole import; per-node/edge events are
        // omitted (the base facts are already written).
        append_log(
            &tx,
            "graph",
            gid.as_str(),
            at,
            actor,
            "graph_imported",
            None,
            &json!({"nodes": nodes.len(), "edges": edges.len()}),
        )?;
        for address in topics {
            insert_topic_binding(&tx, actor, address, TopicTargetKind::Graph, &gid, at)?;
        }
        tx.commit()?;
        Ok((
            Graph {
                id: gid,
                name: name.to_string(),
                description: description.to_string(),
                omega: oid,
                sealed: false,
                prototype: false,
            },
            ids,
        ))
    }

    /// Release a `claimed` node back to `open`. Clears the lease.
    pub fn release(&mut self, actor: &str, node: &HashId) -> Result<()> {
        self.transition(actor, node, "'claimed'", Status::Open, None, None)
    }

    /// Close an `open` or `claimed` node with a resolution (`done`/`failed`/
    /// `abandoned`). `output` attaches an opaque JSON result to the node as part
    /// of the same close transition; `None` leaves any existing output unchanged
    /// (spec-io).
    pub fn close(
        &mut self,
        actor: &str,
        node: &HashId,
        resolution: Status,
        output: Option<&Value>,
    ) -> Result<()> {
        if resolution.status_type() != StatusType::Closed {
            return Err(Error::Conflict("resolution must be a closed status"));
        }
        self.transition(actor, node, "'open', 'claimed'", resolution, None, output)
    }

    /// Reopen a `closed` node to `open`. Clears the lease.
    pub fn reopen(&mut self, actor: &str, node: &HashId) -> Result<()> {
        self.transition(actor, node, "'closed'", Status::Open, None, None)
    }

    /// Append an operator note to a node's log (spec-notes). `kind="note"`, a
    /// validated `topic`, and opaque JSON `data`. Allowed on any live node in any
    /// status (open/claimed/closed); rejected on a tombstoned or absent node, and
    /// respects the seal like any other mutation. Returns the appended entry.
    pub fn add_note(
        &mut self,
        actor: &str,
        node: &HashId,
        topic: &str,
        data: &Value,
    ) -> Result<LogEntry> {
        self.validate_note_topic(topic)?;
        let at = now_ns();
        let tx = self.write_tx()?;
        let gid = graph_of_node(&tx, node)?;
        ensure_not_sealed(&tx, gid.as_str())?;
        // A note is allowed on any live node regardless of status; only tombstoned
        // or absent is rejected. `node_status` filters `tombstoned = 0`, so `None`
        // covers both cases.
        node_status(&tx, node)?.ok_or(Error::NotFound("node"))?;
        let (id, seq) = append_log(
            &tx,
            "node",
            node.as_str(),
            at,
            actor,
            "note",
            Some(topic),
            data,
        )?;
        tx.commit()?;
        Ok(LogEntry {
            id,
            seq,
            at,
            actor: actor.to_string(),
            kind: "note".to_string(),
            topic: Some(topic.to_string()),
            data: data.clone(),
        })
    }

    /// Append an operator note directly to a graph's log (spec-notes). Allowed
    /// on open or complete graphs and prototypes; rejected when the graph is
    /// absent or sealed. Returns the appended entry.
    pub fn add_graph_note(
        &mut self,
        actor: &str,
        graph: &HashId,
        topic: &str,
        data: &Value,
    ) -> Result<LogEntry> {
        self.validate_note_topic(topic)?;
        let at = now_ns();
        let tx = self.write_tx()?;
        ensure_not_sealed(&tx, graph.as_str())?;
        let (id, seq) = append_log(
            &tx,
            "graph",
            graph.as_str(),
            at,
            actor,
            "note",
            Some(topic),
            data,
        )?;
        tx.commit()?;
        Ok(LogEntry {
            id,
            seq,
            at,
            actor: actor.to_string(),
            kind: "note".to_string(),
            topic: Some(topic.to_string()),
            data: data.clone(),
        })
    }

    /// Extend a claimed node's lease to `now + LEASE_TTL_NS` (spec-ops). Errors
    /// with `Conflict` if the node is not currently claimed. Logs a `heartbeat`
    /// event to the node and its graph.
    pub fn heartbeat(&mut self, actor: &str, node: &HashId) -> Result<()> {
        let at = now_ns();
        let lease = at + LEASE_TTL_NS;
        let tx = self.write_tx()?;
        let gid = graph_of_node(&tx, node)?;
        let n = tx.execute(
            "UPDATE nodes SET lease_expires_at = ?2 WHERE id = ?1 AND tombstoned = 0
             AND status IN (SELECT name FROM statuses WHERE type = 'claimed')",
            params![node.as_str(), lease],
        )?;
        if n == 0 {
            return Err(Error::Conflict("node is not claimed"));
        }
        append_log(
            &tx,
            "node",
            node.as_str(),
            at,
            actor,
            "heartbeat",
            None,
            &json!({}),
        )?;
        append_log(
            &tx,
            "graph",
            gid.as_str(),
            at,
            actor,
            "heartbeat",
            None,
            &json!({"node": node.as_str()}),
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Flip every expired claimed node of `graph` back to `open`, clearing its
    /// lease and logging a `lease_expired` graph event per node (spec-ops).
    /// Returns the reclaimed count. A live (heartbeat) claim is never taken.
    pub fn reclaim_expired(&mut self, actor: &str, graph: &HashId) -> Result<usize> {
        let at = now_ns();
        let tx = self.write_tx()?;
        let n = reclaim_expired_in(&tx, actor, graph, at)?;
        tx.commit()?;
        Ok(n)
    }

    /// Checkpoint the WAL into the database (`TRUNCATE` mode), so committed rows
    /// are not stranded in the `-wal` sidecar (spec-ops durable shutdown). The
    /// pragma returns a status row, which is intentionally ignored.
    pub fn checkpoint(&self) -> Result<()> {
        self.conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        Ok(())
    }

    /// Compare-and-swap a node's status: succeed only if its current status type
    /// is in `allowed_from_types` (a SQL fragment of quoted type literals). `lease`
    /// sets `lease_expires_at` on success — `Some(ts)` when claiming, `None` to
    /// clear it on release/close/reopen (spec-ops). `output` writes the node's
    /// opaque JSON result when `Some` (a close); `None` leaves it unchanged
    /// (spec-io).
    fn transition(
        &mut self,
        actor: &str,
        node: &HashId,
        allowed_from_types: &str,
        new_status: Status,
        lease: Option<i64>,
        output: Option<&Value>,
    ) -> Result<()> {
        let at = now_ns();
        let output_str = match output {
            Some(v) => Some(serde_json::to_string(v)?),
            None => None,
        };
        let tx = self.write_tx()?;
        let gid = graph_of_node(&tx, node)?;
        ensure_not_sealed(&tx, gid.as_str())?;
        // `allowed_from_types` is a fixed internal literal, never caller input.
        // `COALESCE(?4, output)` writes a new output only when one is given; a
        // `None` (SQL NULL bind) leaves the stored output unchanged.
        let sql = format!(
            "UPDATE nodes SET status = ?2, lease_expires_at = ?3, output = COALESCE(?4, output)
             WHERE id = ?1 AND tombstoned = 0
             AND status IN (SELECT name FROM statuses WHERE type IN ({allowed_from_types}))"
        );
        let n = tx.execute(
            &sql,
            params![node.as_str(), new_status.as_str(), lease, output_str],
        )?;
        if n == 0 {
            return Err(Error::Conflict("status precondition not met"));
        }
        let node_data = json!({"to": new_status.as_str()});
        append_log(
            &tx,
            "node",
            node.as_str(),
            at,
            actor,
            "status_changed",
            None,
            &node_data,
        )?;
        append_log(
            &tx,
            "graph",
            gid.as_str(),
            at,
            actor,
            "status_changed",
            None,
            &json!({"node": node.as_str(), "to": new_status.as_str()}),
        )?;
        tx.commit()?;
        Ok(())
    }
}

/// Validate and insert a `from → to` edge inside an open transaction: endpoints
/// must be live nodes of `graph`, `from` is not omega, and the edge must not
/// close a cycle. Idempotent (re-adds a tombstoned edge). Does not log — the
/// caller owns the log entry (one per `add_edge`, one per `import_graph`).
fn insert_edge(
    tx: &rusqlite::Transaction<'_>,
    graph: &HashId,
    from: &HashId,
    to: &HashId,
    omega: &str,
) -> Result<()> {
    ensure_node_in_graph(tx, from, graph)?;
    ensure_node_in_graph(tx, to, graph)?;
    if from.as_str() == omega {
        return Err(Error::Conflict("the omega node has no outgoing edges"));
    }
    if from == to {
        return Err(Error::Cycle);
    }

    // Adding from→to closes a cycle iff `from` is already reachable from `to`.
    let creates_cycle = {
        let mut stmt = tx.prepare(
            "WITH RECURSIVE reach(id) AS (
                SELECT ?2
                UNION
                SELECT e.to_id FROM edges e
                JOIN reach r ON e.from_id = r.id
                JOIN nodes tn ON tn.id = e.to_id
                WHERE e.graph_id = ?1 AND e.tombstoned = 0 AND tn.tombstoned = 0
             )
             SELECT 1 FROM reach WHERE id = ?3 LIMIT 1",
        )?;
        stmt.exists(params![graph.as_str(), to.as_str(), from.as_str()])?
    };
    if creates_cycle {
        return Err(Error::Cycle);
    }

    let id = alloc_edge_id(tx, graph.as_str(), from.as_str(), to.as_str())?;
    tx.execute(
        "INSERT INTO edges(graph_id, from_id, to_id, tombstoned, id) VALUES (?1, ?2, ?3, 0, ?4)
         ON CONFLICT(graph_id, from_id, to_id) DO UPDATE SET tombstoned = 0",
        params![graph.as_str(), from.as_str(), to.as_str(), id.as_str()],
    )?;
    Ok(())
}

/// Flip every expired claimed node of `graph` back to `open` inside an open
/// transaction: a claimed node with a non-null `lease_expires_at < now`. Clears
/// the lease and appends a `lease_expired` graph event per node. Returns the
/// count. Shared by `reclaim_expired` and `claim_next` (spec-ops). Affected ids
/// are read first so each reclaim can be logged individually.
fn reclaim_expired_in(
    tx: &rusqlite::Transaction<'_>,
    actor: &str,
    graph: &HashId,
    now: i64,
) -> Result<usize> {
    let expired: Vec<String> = {
        let mut stmt = tx.prepare(
            "SELECT id FROM nodes
             WHERE graph_id = ?1 AND tombstoned = 0
             AND status IN (SELECT name FROM statuses WHERE type = 'claimed')
             AND lease_expires_at IS NOT NULL AND lease_expires_at < ?2",
        )?;
        let rows = stmt.query_map(params![graph.as_str(), now], |r| r.get::<_, String>(0))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };
    for id in &expired {
        tx.execute(
            "UPDATE nodes SET status = 'open', lease_expires_at = NULL WHERE id = ?1",
            params![id],
        )?;
        append_log(
            tx,
            "graph",
            graph.as_str(),
            now,
            actor,
            "lease_expired",
            None,
            &json!({"node": id}),
        )?;
    }
    Ok(expired.len())
}

fn node_status(tx: &rusqlite::Transaction<'_>, node: &HashId) -> Result<Option<Status>> {
    let name: Option<String> = tx
        .query_row(
            "SELECT status FROM nodes WHERE id = ?1 AND tombstoned = 0",
            params![node.as_str()],
            |r| r.get(0),
        )
        .optional()?;
    Ok(name.and_then(|s| Status::parse(&s)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cog_core::Status;

    /// Backdate a node's lease so it counts as expired. In-crate tests can reach
    /// `conn` directly; the public API only ever sets a future lease.
    fn expire_lease(store: &Store, node: &HashId) {
        store
            .conn
            .execute(
                "UPDATE nodes SET lease_expires_at = 0 WHERE id = ?1",
                params![node.as_str()],
            )
            .unwrap();
    }

    #[test]
    fn reclaim_flips_expired_claims_back_to_open() {
        let mut s = Store::open_in_memory().unwrap();
        let g = s.create_graph("t", "g", "", None).unwrap();
        let a = s.add_node("t", &g.id, "n", &json!({})).unwrap();
        s.claim("t", &a.id).unwrap();
        expire_lease(&s, &a.id);

        let n = s.reclaim_expired("t", &g.id).unwrap();
        assert_eq!(n, 1, "the one expired claim is reclaimed");

        let node = s.get_node(&a.id).unwrap().unwrap();
        assert_eq!(
            node.status,
            Status::Open,
            "reclaim returns the node to open"
        );
        assert_eq!(node.lease_expires_at, None, "reclaim clears the lease");

        // A live claim (fresh lease) is left alone.
        s.claim("t", &a.id).unwrap();
        assert_eq!(s.reclaim_expired("t", &g.id).unwrap(), 0);
    }

    #[test]
    fn reclaim_logs_a_lease_expired_event() {
        let mut s = Store::open_in_memory().unwrap();
        let g = s.create_graph("t", "g", "", None).unwrap();
        let a = s.add_node("t", &g.id, "n", &json!({})).unwrap();
        s.claim("t", &a.id).unwrap();
        expire_lease(&s, &a.id);
        s.reclaim_expired("t", &g.id).unwrap();

        let logged = s
            .graph_log(&g.id)
            .unwrap()
            .iter()
            .any(|e| e.kind == "lease_expired");
        assert!(logged, "reclaim must log a lease_expired graph event");
    }

    #[test]
    fn claim_next_reclaims_an_expired_node_then_hands_it_out() {
        let mut s = Store::open_in_memory().unwrap();
        let g = s.create_graph("t", "g", "", None).unwrap();
        let a = s.add_node("t", &g.id, "n", &json!({})).unwrap();
        s.add_edge("t", &g.id, &a.id, &g.omega).unwrap();

        // A worker claims `a`, then dies: its lease expires.
        let first = s.claim_next("t", &g.id).unwrap().unwrap();
        assert_eq!(first.id, a.id);
        expire_lease(&s, &a.id);

        // The next caller reclaims the dead claim and is handed the same node.
        let second = s.claim_next("t", &g.id).unwrap().unwrap();
        assert_eq!(second.id, a.id, "expired node re-enters the ready set");
        assert!(
            second.lease_expires_at.is_some(),
            "the re-dispatch carries a fresh lease"
        );
    }
}
