//! Reads. Base-fact reads are plain selects; derived reads select from the
//! recursive-CTE views (ADR-0005). Nothing here caches or stores derivation.

use cog_core::{
    Edge, Graph, GraphState, GraphStatus, HashId, Islands, LogEntry, Node, NoteGroup, Status,
};
use rusqlite::types::Value as SqlValue;
use rusqlite::{OptionalExtension, params, params_from_iter};

use crate::{Error, Result, Store};

/// Optional filters for a log read, backing the spec-ops event feed. All three
/// compose. Defaults (all `None`/empty) read the whole log, oldest first.
#[derive(Debug, Clone, Default)]
pub struct LogFilter {
    /// Return only entries with `seq > since` (forward-only). `None` = from the start.
    pub since: Option<i64>,
    /// Return at most this many entries, oldest first. `None` = unbounded.
    pub limit: Option<i64>,
    /// Include only entries whose `kind` is in this set (OR). Empty = every kind.
    pub kinds: Vec<String>,
}

impl Store {
    /// A graph's base facts, or `None` if it does not exist.
    pub fn get_graph(&self, id: &HashId) -> Result<Option<Graph>> {
        let g = self
            .conn
            .query_row(
                "SELECT id, name, description, omega_node_id, sealed, prototype FROM graphs WHERE id = ?1",
                params![id.as_str()],
                |r| {
                    Ok(Graph {
                        id: HashId::from_stored(r.get::<_, String>(0)?),
                        name: r.get(1)?,
                        description: r.get(2)?,
                        omega: HashId::from_stored(r.get::<_, String>(3)?),
                        sealed: r.get::<_, i64>(4)? != 0,
                        prototype: r.get::<_, i64>(5)? != 0,
                    })
                },
            )
            .optional()?;
        Ok(g)
    }

    /// A node's base facts, or `None` if it does not exist. Returns tombstoned
    /// nodes too — the caller asked for it by id.
    pub fn get_node(&self, id: &HashId) -> Result<Option<Node>> {
        let row = self
            .conn
            .query_row(
                "SELECT id, name, content, status, lease_expires_at, output FROM nodes WHERE id = ?1",
                params![id.as_str()],
                |r| {
                    let id: String = r.get(0)?;
                    let name: String = r.get(1)?;
                    let content: String = r.get(2)?;
                    let status: String = r.get(3)?;
                    let lease_expires_at: Option<i64> = r.get(4)?;
                    let output: Option<String> = r.get(5)?;
                    Ok((id, name, content, status, lease_expires_at, output))
                },
            )
            .optional()?;
        match row {
            None => Ok(None),
            Some((id, name, content, status, lease_expires_at, output)) => Ok(Some(Node {
                id: HashId::from_stored(id),
                name,
                content: serde_json::from_str(&content)?,
                status: Status::parse(&status).ok_or(Error::Conflict("unknown stored status"))?,
                lease_expires_at,
                output: parse_output(output)?,
            })),
        }
    }

    /// Every graph, so ids stay discoverable.
    pub fn list_graphs(&self) -> Result<Vec<Graph>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, description, omega_node_id, sealed, prototype FROM graphs ORDER BY created_at",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(Graph {
                id: HashId::from_stored(r.get::<_, String>(0)?),
                name: r.get(1)?,
                description: r.get(2)?,
                omega: HashId::from_stored(r.get::<_, String>(3)?),
                sealed: r.get::<_, i64>(4)? != 0,
                prototype: r.get::<_, i64>(5)? != 0,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// A graph's nodes. Tombstoned nodes are excluded unless `include_tombstoned`.
    pub fn list_nodes(&self, graph: &HashId, include_tombstoned: bool) -> Result<Vec<Node>> {
        let sql = if include_tombstoned {
            "SELECT id, name, content, status, lease_expires_at, output FROM nodes
             WHERE graph_id = ?1 ORDER BY created_at"
        } else {
            "SELECT id, name, content, status, lease_expires_at, output FROM nodes
             WHERE graph_id = ?1 AND tombstoned = 0 ORDER BY created_at"
        };
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map(params![graph.as_str()], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<i64>>(4)?,
                r.get::<_, Option<String>>(5)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, name, content, status, lease_expires_at, output) = row?;
            out.push(Node {
                id: HashId::from_stored(id),
                name,
                content: serde_json::from_str(&content)?,
                status: Status::parse(&status).ok_or(Error::Conflict("unknown stored status"))?,
                lease_expires_at,
                output: parse_output(output)?,
            });
        }
        Ok(out)
    }

    /// Active (non-tombstoned) edges of a graph.
    pub fn list_edges(&self, graph: &HashId) -> Result<Vec<Edge>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, from_id, to_id FROM edges WHERE graph_id = ?1 AND tombstoned = 0",
        )?;
        let rows = stmt.query_map(params![graph.as_str()], |r| {
            Ok(Edge {
                id: HashId::from_stored(r.get::<_, String>(0)?),
                from: HashId::from_stored(r.get::<_, String>(1)?),
                to: HashId::from_stored(r.get::<_, String>(2)?),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// A node's inputs — its predecessors' outputs (spec-io). For each
    /// non-tombstoned incoming edge whose `from` node is also non-tombstoned,
    /// returns the predecessor's `(id, name, output)`. Output is `None` when the
    /// predecessor was closed without one (or is not yet closed). Ordered by
    /// predecessor id for determinism.
    pub fn inputs(
        &self,
        node: &HashId,
    ) -> Result<Vec<(HashId, String, Option<serde_json::Value>)>> {
        let mut stmt = self.conn.prepare(
            "SELECT n.id, n.name, n.output FROM edges e
             JOIN nodes n ON n.id = e.from_id
             WHERE e.to_id = ?1 AND e.tombstoned = 0 AND n.tombstoned = 0
             ORDER BY n.id",
        )?;
        let rows = stmt.query_map(params![node.as_str()], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, name, output) = row?;
            out.push((HashId::from_stored(id), name, parse_output(output)?));
        }
        Ok(out)
    }

    /// A graph's log, ordered by `seq`.
    pub fn graph_log(&self, graph: &HashId) -> Result<Vec<LogEntry>> {
        self.read_log("graph", graph.as_str())
    }

    /// A node's log, ordered by `seq`.
    pub fn node_log(&self, node: &HashId) -> Result<Vec<LogEntry>> {
        self.read_log("node", node.as_str())
    }

    /// An Agent Address's append-only lifecycle and delivery audit log.
    pub fn address_log(&self, address: &HashId) -> Result<Vec<LogEntry>> {
        if self.get_address(address)?.is_none() {
            return Err(Error::NotFound("agent address"));
        }
        self.read_log("agent_address", address.as_str())
    }

    fn read_log(&self, owner_kind: &str, owner_id: &str) -> Result<Vec<LogEntry>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, seq, at, actor, kind, topic, data FROM log_entries
             WHERE owner_kind = ?1 AND owner_id = ?2 ORDER BY seq",
        )?;
        let rows = stmt.query_map(params![owner_kind, owner_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, String>(6)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, seq, at, actor, kind, topic, data) = row?;
            out.push(LogEntry {
                id: HashId::from_stored(id),
                seq,
                at,
                actor,
                kind,
                topic,
                data: serde_json::from_str(&data)?,
            });
        }
        Ok(out)
    }

    /// A graph's log with the event-feed filters applied (spec-ops).
    pub fn graph_log_filtered(&self, graph: &HashId, filter: &LogFilter) -> Result<Vec<LogEntry>> {
        self.read_log_filtered("graph", graph.as_str(), filter)
    }

    /// A node's log with the event-feed filters applied (spec-ops).
    pub fn node_log_filtered(&self, node: &HashId, filter: &LogFilter) -> Result<Vec<LogEntry>> {
        self.read_log_filtered("node", node.as_str(), filter)
    }

    /// Shared filtered log read: forward-only `since`, `kind` allowlist, and
    /// `limit`, always ordered by `seq` ascending. The `kind` and `limit`
    /// placeholders are built dynamically; all values are bound parameters.
    fn read_log_filtered(
        &self,
        owner_kind: &str,
        owner_id: &str,
        filter: &LogFilter,
    ) -> Result<Vec<LogEntry>> {
        let mut sql = String::from(
            "SELECT id, seq, at, actor, kind, topic, data FROM log_entries
             WHERE owner_kind = ? AND owner_id = ?",
        );
        let mut args: Vec<SqlValue> = vec![
            SqlValue::Text(owner_kind.to_string()),
            SqlValue::Text(owner_id.to_string()),
        ];
        if let Some(since) = filter.since {
            sql.push_str(" AND seq > ?");
            args.push(SqlValue::Integer(since));
        }
        if !filter.kinds.is_empty() {
            sql.push_str(" AND kind IN (");
            for (i, k) in filter.kinds.iter().enumerate() {
                if i > 0 {
                    sql.push(',');
                }
                sql.push('?');
                args.push(SqlValue::Text(k.clone()));
            }
            sql.push(')');
        }
        sql.push_str(" ORDER BY seq");
        if let Some(limit) = filter.limit {
            sql.push_str(" LIMIT ?");
            args.push(SqlValue::Integer(limit.max(0)));
        }

        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(args), |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, String>(6)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, seq, at, actor, kind, topic, data) = row?;
            out.push(LogEntry {
                id: HashId::from_stored(id),
                seq,
                at,
                actor,
                kind,
                topic,
                data: serde_json::from_str(&data)?,
            });
        }
        Ok(out)
    }

    /// A node's notes — its log filtered to `kind='note'`, ordered by `seq`
    /// (spec-notes). An optional `topic` filters to a single topic; an empty
    /// topic string is treated as no filter. Returns the notes of a tombstoned
    /// node too — its log is retained.
    pub fn node_notes(&self, node: &HashId, topic: Option<&str>) -> Result<Vec<LogEntry>> {
        self.owner_notes("node", node.as_str(), topic)
    }

    /// A graph's directly-owned notes — its log filtered to `kind='note'`,
    /// ordered by `seq` (spec-notes). An optional `topic` filters to a single
    /// topic; an empty topic string is treated as no filter.
    pub fn graph_notes(&self, graph: &HashId, topic: Option<&str>) -> Result<Vec<LogEntry>> {
        self.owner_notes("graph", graph.as_str(), topic)
    }

    fn owner_notes(
        &self,
        owner_kind: &str,
        owner_id: &str,
        topic: Option<&str>,
    ) -> Result<Vec<LogEntry>> {
        let topic = topic.filter(|t| !t.is_empty());
        let mut stmt = self.conn.prepare(
            "SELECT id, seq, at, actor, kind, topic, data FROM log_entries
             WHERE owner_kind = ?1 AND owner_id = ?2 AND kind = 'note'
             AND (?3 IS NULL OR topic = ?3)
             ORDER BY seq",
        )?;
        let rows = stmt.query_map(params![owner_kind, owner_id, topic], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, String>(6)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, seq, at, actor, kind, topic, data) = row?;
            out.push(LogEntry {
                id: HashId::from_stored(id),
                seq,
                at,
                actor,
                kind,
                topic,
                data: serde_json::from_str(&data)?,
            });
        }
        Ok(out)
    }

    /// Every non-tombstoned node's notes in a graph, grouped by node (spec-notes).
    /// Joins `log_entries` to `nodes`, keeping `kind='note'` node-owned entries.
    /// Groups are ordered by node creation order; notes within a group by `seq`.
    /// A node with no matching note is omitted. An optional `topic` (empty =
    /// absent) filters every group.
    pub fn graph_node_notes(&self, graph: &HashId, topic: Option<&str>) -> Result<Vec<NoteGroup>> {
        let topic = topic.filter(|t| !t.is_empty());
        let mut stmt = self.conn.prepare(
            "SELECT n.id, n.name, le.id, le.seq, le.at, le.actor, le.kind, le.topic, le.data
             FROM log_entries le
             JOIN nodes n ON n.id = le.owner_id
             WHERE le.owner_kind = 'node' AND le.kind = 'note'
             AND n.graph_id = ?1 AND n.tombstoned = 0
             AND (?2 IS NULL OR le.topic = ?2)
             ORDER BY n.created_at, n.id, le.seq",
        )?;
        let rows = stmt.query_map(params![graph.as_str(), topic], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, Option<String>>(7)?,
                r.get::<_, String>(8)?,
            ))
        })?;
        // The query orders all of a node's notes consecutively, so a new node id
        // starts a fresh group.
        let mut out: Vec<NoteGroup> = Vec::new();
        for row in rows {
            let (id, name, entry_id, seq, at, actor, kind, topic, data) = row?;
            let entry = LogEntry {
                id: HashId::from_stored(entry_id),
                seq,
                at,
                actor,
                kind,
                topic,
                data: serde_json::from_str(&data)?,
            };
            match out.last_mut() {
                Some(g) if g.node.as_str() == id => g.notes.push(entry),
                _ => out.push(NoteGroup {
                    node: HashId::from_stored(id),
                    name,
                    notes: vec![entry],
                }),
            }
        }
        Ok(out)
    }

    /// The ready set of a graph — the parallelizable frontier.
    pub fn ready_set(&self, graph: &HashId) -> Result<Vec<HashId>> {
        self.node_id_list("SELECT node_id FROM ready_nodes WHERE graph_id = ?1", graph)
    }

    /// Whether a specific node is ready.
    pub fn is_ready(&self, node: &HashId) -> Result<bool> {
        let found = self
            .conn
            .query_row(
                "SELECT 1 FROM ready_nodes WHERE node_id = ?1",
                params![node.as_str()],
                |_| Ok(()),
            )
            .optional()?;
        Ok(found.is_some())
    }

    /// The island nodes of a graph.
    pub fn islands(&self, graph: &HashId) -> Result<Vec<HashId>> {
        self.node_id_list(
            "SELECT node_id FROM island_nodes WHERE graph_id = ?1",
            graph,
        )
    }

    /// A graph's full derived state: primary status, islands indicator, and the
    /// orthogonal `sealed` lock. `None` if the graph does not exist.
    pub fn graph_state(&self, graph: &HashId) -> Result<Option<GraphState>> {
        // One read transaction so the three views share a single WAL snapshot and
        // cannot report a torn mix of pre- and post-mutation state.
        let tx = self.conn.unchecked_transaction()?;
        let sealed: Option<i64> = tx
            .query_row(
                "SELECT sealed FROM graphs WHERE id = ?1",
                params![graph.as_str()],
                |r| r.get(0),
            )
            .optional()?;
        let Some(sealed) = sealed else {
            return Ok(None);
        };
        let status: String = tx.query_row(
            "SELECT status FROM graph_primary_status WHERE graph_id = ?1",
            params![graph.as_str()],
            |r| r.get(0),
        )?;
        let islands: String = tx.query_row(
            "SELECT islands FROM graph_islands WHERE graph_id = ?1",
            params![graph.as_str()],
            |r| r.get(0),
        )?;
        Ok(Some(GraphState {
            status: parse_graph_status(&status)?,
            islands: parse_islands(&islands)?,
            sealed: sealed != 0,
        }))
    }

    fn node_id_list(&self, sql: &str, graph: &HashId) -> Result<Vec<HashId>> {
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map(params![graph.as_str()], |r| {
            Ok(HashId::from_stored(r.get::<_, String>(0)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }
}

/// Parse a stored output JSON string into a `Value`, or `None` when the column
/// is NULL (spec-io: a node closed without an output).
fn parse_output(stored: Option<String>) -> Result<Option<serde_json::Value>> {
    match stored {
        None => Ok(None),
        Some(s) => Ok(Some(serde_json::from_str(&s)?)),
    }
}

fn parse_graph_status(s: &str) -> Result<GraphStatus> {
    match s {
        "open" => Ok(GraphStatus::Open),
        "ready_set_zero" => Ok(GraphStatus::ReadySetZero),
        "complete" => Ok(GraphStatus::Complete),
        _ => Err(Error::Conflict("unknown derived graph status")),
    }
}

fn parse_islands(s: &str) -> Result<Islands> {
    match s {
        "none" => Ok(Islands::None),
        "incomplete" => Ok(Islands::Incomplete),
        "complete" => Ok(Islands::Complete),
        _ => Err(Error::Conflict("unknown derived islands indicator")),
    }
}
