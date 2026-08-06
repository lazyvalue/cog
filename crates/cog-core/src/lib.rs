//! Cog core domain model.
//!
//! PROVISIONAL scaffold. The types here sketch the domain named in the project
//! brief (Graph / Node / Edge, hash-based ids, node status). They are not yet
//! governed by a spec — run `/spec` to settle the id scheme, status derivation,
//! and mutation rules before building storage or the CLI on top of them.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// A content-addressed identifier.
///
/// PROVISIONAL: full-length lowercase hex SHA-256 of the input bytes. The final
/// scheme (length, prefix, collision handling) is a spec decision — see
/// `docs/backlog.md`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HashId(String);

impl HashId {
    /// Derive an id from arbitrary content bytes.
    pub fn of(content: &[u8]) -> Self {
        let digest = Sha256::digest(content);
        HashId(hex(&digest))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Lifecycle status of a single node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NodeStatus {
    Open,
    Claimed,
    Closed,
}

/// A unit of work in a graph.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Node {
    pub id: HashId,
    /// Typically a task description; may be arbitrary structured JSON.
    pub content: serde_json::Value,
    /// Append-only log of updates.
    pub log: Vec<serde_json::Value>,
    pub status: NodeStatus,
}

/// A directional dependency: `from` must close before `to` is reachable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edge {
    pub from: HashId,
    pub to: HashId,
}

/// A directed acyclic graph of related tasks (analogous to an epic).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Graph {
    pub id: HashId,
    pub name: String,
    pub description: String,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_id_is_deterministic() {
        assert_eq!(HashId::of(b"task"), HashId::of(b"task"));
        assert_ne!(HashId::of(b"task"), HashId::of(b"other"));
    }

    #[test]
    fn hash_id_is_hex_sha256() {
        let id = HashId::of(b"");
        assert_eq!(
            id.as_str(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }
}
