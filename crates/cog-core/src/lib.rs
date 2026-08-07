//! Cog core domain model.
//!
//! Types and id derivation for the graph substrate (see `docs/specs/spec-graph.md`).
//! Per ADR-0004, derivation (readiness, graph status, reachability, islands) lives
//! in SQL in `cog-store`, not here — this crate carries no derivation logic, only
//! the domain types those queries map to and return.

pub mod id;
pub mod model;
pub mod render;
pub mod status;
pub mod topic;

pub use id::{adaptive_length, graph_id, node_id, HashId};
pub use model::{Edge, Graph, GraphState, GraphStatus, Islands, LogEntry, Node, NoteGroup};
pub use status::{Status, StatusType};
pub use topic::{validate_topic, TopicError, MAX_TOPIC_LEN};
