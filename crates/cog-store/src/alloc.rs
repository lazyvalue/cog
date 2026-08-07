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
    kind: &str,
    data: &Value,
) -> Result<i64> {
    let seq: i64 = tx.query_row(
        "SELECT COALESCE(MAX(seq), -1) + 1 FROM log_entries WHERE owner_kind = ?1 AND owner_id = ?2",
        params![owner_kind, owner_id],
        |r| r.get(0),
    )?;
    tx.execute(
        "INSERT INTO log_entries(owner_kind, owner_id, seq, at, kind, data)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![owner_kind, owner_id, seq, at, kind, data.to_string()],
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
