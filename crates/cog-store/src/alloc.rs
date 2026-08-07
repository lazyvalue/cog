//! Transaction-scoped helpers shared by the mutations: id allocation, the log
//! append with per-owner `seq`, the server clock, and precondition checks.

use std::time::{SystemTime, UNIX_EPOCH};

use cog_core::{adaptive_length, graph_id, node_id, HashId};
use rusqlite::{params, OptionalExtension, Transaction};
use serde_json::Value;

use crate::{Error, Result};

/// Server wall-clock in unix nanoseconds.
pub(crate) fn now_ns() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as i64)
        .unwrap_or(0)
}

/// Allocate an unused node id: adaptive length from the current node count, then
/// bump the nonce and grow the length until a free id is found (spec-graph).
pub(crate) fn alloc_node_id(
    tx: &Transaction<'_>,
    content: &str,
    creator: &str,
    created_ns: i64,
) -> Result<HashId> {
    let count: i64 = tx.query_row("SELECT COUNT(*) FROM nodes", [], |r| r.get(0))?;
    let base = adaptive_length(count as u64);
    for length in base..=cog_core::id::MAX_LEN {
        for nonce in 0..100u64 {
            let candidate = node_id(content, creator, created_ns, nonce, length);
            if !id_exists(tx, "nodes", &candidate)? {
                return Ok(candidate);
            }
        }
    }
    Err(Error::IdExhausted)
}

/// Allocate an unused graph id, same scheme over graph creation metadata.
pub(crate) fn alloc_graph_id(
    tx: &Transaction<'_>,
    name: &str,
    description: &str,
    created_ns: i64,
) -> Result<HashId> {
    let count: i64 = tx.query_row("SELECT COUNT(*) FROM graphs", [], |r| r.get(0))?;
    let base = adaptive_length(count as u64);
    for length in base..=cog_core::id::MAX_LEN {
        for nonce in 0..100u64 {
            let candidate = graph_id(name, description, created_ns, nonce, length);
            if !id_exists(tx, "graphs", &candidate)? {
                return Ok(candidate);
            }
        }
    }
    Err(Error::IdExhausted)
}

fn id_exists(tx: &Transaction<'_>, table: &str, id: &HashId) -> Result<bool> {
    // `table` is a fixed internal literal, never caller input.
    let sql = format!("SELECT 1 FROM {table} WHERE id = ?1");
    let found = tx
        .query_row(&sql, params![id.as_str()], |_| Ok(()))
        .optional()?;
    Ok(found.is_some())
}

/// Append a log entry, allocating the next `seq` for this owner inside the
/// transaction. Returns the assigned `seq`.
pub(crate) fn append_log(
    tx: &Transaction<'_>,
    owner_kind: &str,
    owner_id: &str,
    at: i64,
    actor: &str,
    kind: &str,
    topic: Option<&str>,
    data: &Value,
) -> Result<i64> {
    let seq: i64 = tx.query_row(
        "SELECT COALESCE(MAX(seq), -1) + 1 FROM log_entries WHERE owner_kind = ?1 AND owner_id = ?2",
        params![owner_kind, owner_id],
        |r| r.get(0),
    )?;
    tx.execute(
        "INSERT INTO log_entries(owner_kind, owner_id, seq, at, actor, kind, topic, data)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![owner_kind, owner_id, seq, at, actor, kind, topic, data.to_string()],
    )?;
    Ok(seq)
}

/// Reject if the graph is sealed. Seal/unseal are exempt and do not call this.
pub(crate) fn ensure_not_sealed(tx: &Transaction<'_>, graph_id: &str) -> Result<()> {
    let sealed: Option<i64> = tx
        .query_row(
            "SELECT sealed FROM graphs WHERE id = ?1",
            params![graph_id],
            |r| r.get(0),
        )
        .optional()?;
    match sealed {
        None => Err(Error::NotFound("graph")),
        Some(0) => Ok(()),
        Some(_) => Err(Error::Sealed),
    }
}

/// The graph a node belongs to, or `NotFound`.
pub(crate) fn graph_of_node(tx: &Transaction<'_>, node: &HashId) -> Result<HashId> {
    let gid: Option<String> = tx
        .query_row(
            "SELECT graph_id FROM nodes WHERE id = ?1",
            params![node.as_str()],
            |r| r.get(0),
        )
        .optional()?;
    gid.map(HashId::from_stored).ok_or(Error::NotFound("node"))
}

/// Confirm a node exists, is not tombstoned, and belongs to `graph`. Used to
/// validate edge endpoints, which must be live nodes of the same graph.
pub(crate) fn ensure_node_in_graph(
    tx: &Transaction<'_>,
    node: &HashId,
    graph: &HashId,
) -> Result<()> {
    let row: Option<(String, i64)> = tx
        .query_row(
            "SELECT graph_id, tombstoned FROM nodes WHERE id = ?1",
            params![node.as_str()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    match row {
        None => Err(Error::NotFound("node")),
        Some((g, _)) if g != graph.as_str() => Err(Error::CrossGraph),
        Some((_, tombstoned)) if tombstoned != 0 => Err(Error::Conflict("edge endpoint is removed")),
        Some(_) => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Store;

    /// Identical `(content, creator, created_ns)` yields the same nonce-0 id, so
    /// the second allocation must skip past the row the first one took. This is
    /// the collision fallback the api.rs tests only reach via differing timestamps.
    #[test]
    fn nonce_advances_past_a_taken_id() {
        let mut store = Store::open_in_memory().unwrap();
        let tx = store.write_tx().unwrap();
        // A graph to satisfy the nodes.graph_id foreign key.
        tx.execute(
            "INSERT INTO graphs(id, name, description, omega_node_id, created_at)
             VALUES ('g', 'n', 'd', 'omega', 0)",
            [],
        )
        .unwrap();

        let content = "{}";
        let creator = "tester";
        let created_ns = 42;

        // First allocation lands on the nonce-0 candidate at the base length.
        let first = alloc_node_id(&tx, content, creator, created_ns).unwrap();
        assert_eq!(first, node_id(content, creator, created_ns, 0, 3));
        tx.execute(
            "INSERT INTO nodes(id, graph_id, content, status, created_at)
             VALUES (?1, 'g', ?2, 'open', 0)",
            params![first.as_str(), content],
        )
        .unwrap();

        // Same inputs: nonce 0 collides, so the loop advances to nonce 1.
        let second = alloc_node_id(&tx, content, creator, created_ns).unwrap();
        assert_ne!(first, second, "nonce loop must skip the taken id");
        assert_eq!(second, node_id(content, creator, created_ns, 1, 3));

        tx.commit().unwrap();
    }
}
