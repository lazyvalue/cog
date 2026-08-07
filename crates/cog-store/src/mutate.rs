//! Mutations. Each is one transaction that writes the base-fact change and
//! appends its log entry(ies). Structural changes log to the graph; status
//! transitions and content edits log to both the node and the graph
//! (spec-storage, ADR-0002).

use cog_core::{Graph, HashId, Node, Status, StatusType};
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};

use crate::alloc::{
    alloc_graph_id, alloc_node_id, append_log, ensure_node_in_graph, ensure_not_sealed,
    graph_of_node, now_ns,
};
use crate::{Error, Result, Store};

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
            "INSERT INTO nodes(id, graph_id, content, status, tombstoned, created_at)
             VALUES (?1, ?2, ?3, 'open', 0, ?4)",
            params![oid.as_str(), gid.as_str(), omega_str, at],
        )?;
        append_log(&tx, "graph", gid.as_str(), at, "graph_created", &json!({"actor": actor}))?;
        append_log(
            &tx,
            "graph",
            gid.as_str(),
            at,
            "node_added",
            &json!({"actor": actor, "node": oid.as_str(), "omega": true}),
        )?;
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
        append_log(&tx, "graph", graph.as_str(), at, "graph_edited", &json!({"actor": actor}))?;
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
        append_log(&tx, "graph", graph.as_str(), at, kind, &json!({"actor": actor}))?;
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
        append_log(&tx, "graph", graph.as_str(), at, kind, &json!({"actor": actor}))?;
        tx.commit()?;
        Ok(())
    }

    /// Add a node to a graph. Starts `open`.
    pub fn add_node(&mut self, actor: &str, graph: &HashId, content: &Value) -> Result<Node> {
        let at = now_ns();
        let content_str = serde_json::to_string(content)?;
        let tx = self.write_tx()?;
        ensure_not_sealed(&tx, graph.as_str())?;
        let nid = alloc_node_id(&tx, &content_str, actor, at)?;
        tx.execute(
            "INSERT INTO nodes(id, graph_id, content, status, tombstoned, created_at)
             VALUES (?1, ?2, ?3, 'open', 0, ?4)",
            params![nid.as_str(), graph.as_str(), content_str, at],
        )?;
        append_log(
            &tx,
            "graph",
            graph.as_str(),
            at,
            "node_added",
            &json!({"actor": actor, "node": nid.as_str()}),
        )?;
        tx.commit()?;
        Ok(Node {
            id: nid,
            content: content.clone(),
            status: Status::Open,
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
        append_log(&tx, "node", node.as_str(), at, "content_edited", &json!({"actor": actor}))?;
        append_log(
            &tx,
            "graph",
            gid.as_str(),
            at,
            "content_edited",
            &json!({"actor": actor, "node": node.as_str()}),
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
            "node_removed",
            &json!({"actor": actor, "node": node.as_str()}),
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

        tx.execute(
            "INSERT INTO edges(graph_id, from_id, to_id, tombstoned) VALUES (?1, ?2, ?3, 0)
             ON CONFLICT(graph_id, from_id, to_id) DO UPDATE SET tombstoned = 0",
            params![graph.as_str(), from.as_str(), to.as_str()],
        )?;
        append_log(
            &tx,
            "graph",
            graph.as_str(),
            at,
            "edge_added",
            &json!({"actor": actor, "from": from.as_str(), "to": to.as_str()}),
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
            "edge_removed",
            &json!({"actor": actor, "from": from.as_str(), "to": to.as_str()}),
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Claim an `open` node. Fails if it is not currently open (compare-and-swap).
    pub fn claim(&mut self, actor: &str, node: &HashId) -> Result<()> {
        self.transition(actor, node, "'open'", Status::Claimed)
    }

    /// Release a `claimed` node back to `open`.
    pub fn release(&mut self, actor: &str, node: &HashId) -> Result<()> {
        self.transition(actor, node, "'claimed'", Status::Open)
    }

    /// Close an `open` or `claimed` node with a resolution (`done`/`failed`/
    /// `abandoned`).
    pub fn close(&mut self, actor: &str, node: &HashId, resolution: Status) -> Result<()> {
        if resolution.status_type() != StatusType::Closed {
            return Err(Error::Conflict("resolution must be a closed status"));
        }
        self.transition(actor, node, "'open', 'claimed'", resolution)
    }

    /// Reopen a `closed` node to `open`.
    pub fn reopen(&mut self, actor: &str, node: &HashId) -> Result<()> {
        self.transition(actor, node, "'closed'", Status::Open)
    }

    /// Compare-and-swap a node's status: succeed only if its current status type
    /// is in `allowed_from_types` (a SQL fragment of quoted type literals).
    fn transition(
        &mut self,
        actor: &str,
        node: &HashId,
        allowed_from_types: &str,
        new_status: Status,
    ) -> Result<()> {
        let at = now_ns();
        let tx = self.write_tx()?;
        let gid = graph_of_node(&tx, node)?;
        ensure_not_sealed(&tx, gid.as_str())?;
        // `allowed_from_types` is a fixed internal literal, never caller input.
        let sql = format!(
            "UPDATE nodes SET status = ?2 WHERE id = ?1 AND tombstoned = 0
             AND status IN (SELECT name FROM statuses WHERE type IN ({allowed_from_types}))"
        );
        let n = tx.execute(&sql, params![node.as_str(), new_status.as_str()])?;
        if n == 0 {
            return Err(Error::Conflict("status precondition not met"));
        }
        let node_data = json!({"actor": actor, "to": new_status.as_str()});
        append_log(&tx, "node", node.as_str(), at, "status_changed", &node_data)?;
        append_log(
            &tx,
            "graph",
            gid.as_str(),
            at,
            "status_changed",
            &json!({"actor": actor, "node": node.as_str(), "to": new_status.as_str()}),
        )?;
        tx.commit()?;
        Ok(())
    }
}

fn node_status(
    tx: &rusqlite::Transaction<'_>,
    node: &HashId,
) -> Result<Option<Status>> {
    let name: Option<String> = tx
        .query_row(
            "SELECT status FROM nodes WHERE id = ?1 AND tombstoned = 0",
            params![node.as_str()],
            |r| r.get(0),
        )
        .optional()?;
    Ok(name.and_then(|s| Status::from_str(&s)))
}
