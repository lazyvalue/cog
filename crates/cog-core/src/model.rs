//! Logical domain records.
//!
//! These are the logical shapes of the base facts and derived reads. Storage
//! columns (graph_id, tombstoned, created_at) and log ownership live in
//! `cog-store`; these records carry only the domain fields a caller works with.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::id::HashId;
use crate::status::Status;

/// A unit of work. `content` is opaque JSON cog never interprets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Node {
    pub id: HashId,
    pub name: String,
    pub content: Value,
    pub status: Status,
    /// Server wall-clock nanoseconds when the claim lease expires, or `None` when
    /// the node is not claimed.
    pub lease_expires_at: Option<i64>,
    /// A node's result, opaque JSON attached at close; `None` until set.
    pub output: Option<Value>,
}

/// A directional dependency: `from` must close before `to` is reachable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edge {
    pub id: HashId,
    pub from: HashId,
    pub to: HashId,
}

/// A graph's base facts. Its nodes and edges are queried from the store, not
/// embedded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Graph {
    pub id: HashId,
    pub name: String,
    pub description: String,
    pub omega: HashId,
    pub sealed: bool,
    pub prototype: bool,
}

/// One append-only log entry, shared shape for node and graph logs. `seq` is the
/// authoritative order; `at` is server wall-clock nanoseconds. `actor` is the
/// author of every entry (system or note); `topic` is set only on notes and
/// omitted from the JSON when absent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogEntry {
    pub id: HashId,
    pub seq: i64,
    pub at: i64,
    pub actor: String,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub topic: Option<String>,
    pub data: Value,
}

/// One immutable entry in the installation-wide mutation journal. `event_id`
/// is the durable resume cursor; the remaining metadata tells clients which
/// materialized views to invalidate before reading their canonical state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallationEvent {
    pub event_id: i64,
    pub at: i64,
    pub actor: String,
    pub kind: String,
    pub entity_kind: String,
    pub entity_id: String,
    pub graph_id: Option<HashId>,
    pub address_id: Option<HashId>,
    pub topic_addresses: Vec<String>,
    pub data: Value,
}

/// A bounded installation event recall plus the high-water cursor observed by
/// the same read. `limit=0` is the cheap cursor-discovery operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallationEventPage {
    pub cursor: i64,
    pub events: Vec<InstallationEvent>,
}

/// A node's notes, grouped for the `graph_node_notes` read. Carries the node's id
/// and name alongside its notes ordered by `seq`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteGroup {
    pub node: HashId,
    pub name: String,
    pub notes: Vec<LogEntry>,
}

/// Primary derived graph status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GraphStatus {
    Open,
    ReadySetZero,
    Complete,
}

/// Orthogonal islands indicator; `None` when the graph has no island nodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Islands {
    None,
    Incomplete,
    Complete,
}

/// The full derived state of a graph: primary status, islands indicator, and the
/// orthogonal operator `sealed` lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphState {
    pub status: GraphStatus,
    pub islands: Islands,
    pub sealed: bool,
}
