//! Transaction-scoped helpers shared by the mutations: id allocation, the log
//! append with per-owner `seq`, the server clock, and precondition checks.

use std::time::{SystemTime, UNIX_EPOCH};

use cog_core::{
    HashId, adaptive_length, agent_address_id, chat_entry_id, chat_id, edge_id, graph_id,
    log_entry_id, mail_entry_id, mail_id, node_id,
};
use rusqlite::{OptionalExtension, Transaction, params};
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

fn alloc_domain_id(
    tx: &Transaction<'_>,
    table: &str,
    mut derive: impl FnMut(u64, usize) -> HashId,
) -> Result<HashId> {
    let count: i64 = tx.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))?;
    let base = adaptive_length(count as u64);
    for length in base..=cog_core::id::MAX_LEN {
        for nonce in 0..100u64 {
            let candidate = derive(nonce, length);
            if !id_exists(tx, table, &candidate)? {
                return Ok(candidate);
            }
        }
    }
    Err(Error::IdExhausted)
}

pub(crate) fn alloc_edge_id(
    tx: &Transaction<'_>,
    graph: &str,
    from: &str,
    to: &str,
) -> Result<HashId> {
    alloc_domain_id(tx, "edges", |nonce, length| {
        edge_id(graph, from, to, nonce, length)
    })
}

pub(crate) fn alloc_log_id(
    tx: &Transaction<'_>,
    owner_kind: &str,
    owner_id: &str,
    seq: i64,
) -> Result<HashId> {
    alloc_domain_id(tx, "log_entries", |nonce, length| {
        log_entry_id(owner_kind, owner_id, seq, nonce, length)
    })
}

pub(crate) fn alloc_address_id(
    tx: &Transaction<'_>,
    name: &str,
    provider: &str,
    session: &str,
    at: i64,
) -> Result<HashId> {
    alloc_domain_id(tx, "agent_addresses", |nonce, length| {
        agent_address_id(name, provider, session, at, nonce, length)
    })
}

pub(crate) fn alloc_mail_id(
    tx: &Transaction<'_>,
    name: &str,
    creator: &str,
    at: i64,
) -> Result<HashId> {
    alloc_domain_id(tx, "mails", |nonce, length| {
        mail_id(name, creator, at, nonce, length)
    })
}

pub(crate) fn alloc_mail_entry_id(
    tx: &Transaction<'_>,
    mail: &str,
    from: &str,
    event_id: i64,
) -> Result<HashId> {
    alloc_domain_id(tx, "mail_entries", |nonce, length| {
        mail_entry_id(mail, from, event_id, nonce, length)
    })
}

pub(crate) fn alloc_chat_id(
    tx: &Transaction<'_>,
    name: &str,
    creator: &str,
    at: i64,
) -> Result<HashId> {
    alloc_domain_id(tx, "chats", |nonce, length| {
        chat_id(name, creator, at, nonce, length)
    })
}

pub(crate) fn alloc_chat_entry_id(
    tx: &Transaction<'_>,
    chat: &str,
    from: &str,
    event_id: i64,
) -> Result<HashId> {
    alloc_domain_id(tx, "chat_entries", |nonce, length| {
        chat_entry_id(chat, from, event_id, nonce, length)
    })
}

pub(crate) fn communication_event_high_water(tx: &Transaction<'_>) -> Result<i64> {
    Ok(tx
        .query_row(
            "SELECT MAX(event_id) FROM (
             SELECT event_id FROM mail_entries
             UNION ALL
             SELECT event_id FROM chat_entries
         )",
            [],
            |row| row.get::<_, Option<i64>>(0),
        )?
        .unwrap_or(0))
}

pub(crate) fn next_communication_event_id(tx: &Transaction<'_>) -> Result<i64> {
    Ok(communication_event_high_water(tx)?.saturating_add(1))
}

/// Append a log entry, allocating its object id and next owner-local `seq`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn append_log(
    tx: &Transaction<'_>,
    owner_kind: &str,
    owner_id: &str,
    at: i64,
    actor: &str,
    kind: &str,
    topic: Option<&str>,
    data: &Value,
) -> Result<(HashId, i64)> {
    let seq: i64 = tx.query_row(
        "SELECT COALESCE(MAX(seq), -1) + 1 FROM log_entries WHERE owner_kind = ?1 AND owner_id = ?2",
        params![owner_kind, owner_id],
        |r| r.get(0),
    )?;
    let id = alloc_log_id(tx, owner_kind, owner_id, seq)?;
    tx.execute(
        "INSERT INTO log_entries(owner_kind, owner_id, seq, at, actor, kind, topic, data, id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            owner_kind,
            owner_id,
            seq,
            at,
            actor,
            kind,
            topic,
            data.to_string(),
            id.as_str()
        ],
    )?;
    append_owner_event(tx, owner_kind, owner_id, at, actor, kind, data)?;
    Ok((id, seq))
}

/// Append one event to the installation-wide mutation journal. Callers keep it
/// in the mutation transaction, so rollback and publication are atomic.
#[allow(clippy::too_many_arguments)]
pub(crate) fn append_installation_event(
    tx: &Transaction<'_>,
    at: i64,
    actor: &str,
    kind: &str,
    entity_kind: &str,
    entity_id: &str,
    graph_id: Option<&str>,
    address_id: Option<&str>,
    topic_addresses: &[String],
    data: &Value,
) -> Result<i64> {
    tx.execute(
        "INSERT INTO installation_events(
             at, actor, kind, entity_kind, entity_id, graph_id, address_id,
             topic_addresses, data
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            at,
            actor,
            kind,
            entity_kind,
            entity_id,
            graph_id,
            address_id,
            serde_json::to_string(topic_addresses)?,
            data.to_string(),
        ],
    )?;
    Ok(tx.last_insert_rowid())
}

/// Convert an owner-local log append into an installation event enriched with
/// Graph, Agent Address, and live Topic Address invalidation metadata.
fn append_owner_event(
    tx: &Transaction<'_>,
    owner_kind: &str,
    owner_id: &str,
    at: i64,
    actor: &str,
    kind: &str,
    data: &Value,
) -> Result<()> {
    let graph_id = match owner_kind {
        "graph" => Some(owner_id.to_owned()),
        "node" => tx
            .query_row(
                "SELECT graph_id FROM nodes WHERE id = ?1",
                params![owner_id],
                |row| row.get::<_, String>(0),
            )
            .optional()?,
        _ => None,
    };
    let address_id = if owner_kind == "agent_address" {
        Some(owner_id.to_owned())
    } else {
        ["address", "from", "creator"]
            .into_iter()
            .find_map(|key| data.get(key).and_then(Value::as_str).map(str::to_owned))
    };
    let topic_target = match owner_kind {
        "graph" => Some(("graph", owner_id)),
        "node" => graph_id.as_deref().map(|id| ("graph", id)),
        "mail" => Some(("bulletin", owner_id)),
        "chat" => Some(("chat", owner_id)),
        _ => None,
    };
    let topic_addresses = if let Some((target_kind, target_id)) = topic_target {
        let mut stmt = tx.prepare(
            "SELECT address FROM topic_bindings
             WHERE target_kind = ?1 AND target_id = ?2 AND tombstoned_at IS NULL
             ORDER BY address",
        )?;
        stmt.query_map(params![target_kind, target_id], |row| {
            row.get::<_, String>(0)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
    } else {
        Vec::new()
    };
    append_installation_event(
        tx,
        at,
        actor,
        kind,
        owner_kind,
        owner_id,
        graph_id.as_deref(),
        address_id.as_deref(),
        &topic_addresses,
        data,
    )?;
    Ok(())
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
        Some((_, tombstoned)) if tombstoned != 0 => {
            Err(Error::Conflict("edge endpoint is removed"))
        }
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
