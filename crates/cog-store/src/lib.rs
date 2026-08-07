//! SQLite persistence for the graph substrate. See `docs/specs/spec-storage.md`.
//!
//! This module owns opening the database: connection configuration (WAL,
//! `busy_timeout`, foreign keys), forward-only migrations tracked by
//! `PRAGMA user_version`, and seeding the `statuses` lookup from
//! [`cog_core::Status`]. Mutations and reads build on top.

use std::path::Path;

use cog_core::Status;
use rusqlite::{params, Connection};

mod alloc;
mod mutate;
mod read;

/// Ordered, forward-only schema migrations. Index `i` migrates `user_version`
/// from `i` to `i+1`.
const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/0001_init.sql"),
    include_str!("../migrations/0002_prototype.sql"),
    include_str!("../migrations/0003_node_name.sql"),
    include_str!("../migrations/0004_lease.sql"),
    include_str!("../migrations/0005_output.sql"),
    include_str!("../migrations/0006_log_actor_topic.sql"),
];

/// A handle to an open cog database.
pub struct Store {
    conn: Connection,
}

impl Store {
    /// Open (creating if needed) the database at `path`, running any pending
    /// migrations and seeding the status lookup.
    pub fn open(path: impl AsRef<Path>) -> Result<Store> {
        Store::from_connection(Connection::open(path)?)
    }

    /// Open a private in-memory database. Primarily for tests.
    pub fn open_in_memory() -> Result<Store> {
        Store::from_connection(Connection::open_in_memory()?)
    }

    fn from_connection(mut conn: Connection) -> Result<Store> {
        configure(&conn)?;
        migrate(&mut conn)?;
        seed_statuses(&mut conn)?;
        Ok(Store { conn })
    }

    /// Begin a write transaction with `BEGIN IMMEDIATE` so the write lock is taken
    /// up front. A mutation reads before it writes, and a DEFERRED transaction
    /// would fail to upgrade under concurrent WAL writers instead of waiting on
    /// `busy_timeout` (spec-storage: a blocked writer waits, not errors).
    pub(crate) fn write_tx(&mut self) -> Result<rusqlite::Transaction<'_>> {
        Ok(self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?)
    }
}

fn configure(conn: &Connection) -> Result<()> {
    // WAL for concurrent readers alongside the single writer; busy_timeout so a
    // blocked writer waits rather than erroring; foreign keys are per-connection.
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA foreign_keys = ON;
         PRAGMA busy_timeout = 5000;",
    )?;
    Ok(())
}

fn migrate(conn: &mut Connection) -> Result<()> {
    let mut version: usize = conn.query_row("PRAGMA user_version", [], |r| {
        r.get::<_, i64>(0).map(|v| v as usize)
    })?;
    if version >= MIGRATIONS.len() {
        return Ok(());
    }
    let tx = conn.transaction()?;
    while version < MIGRATIONS.len() {
        tx.execute_batch(MIGRATIONS[version])?;
        version += 1;
    }
    // user_version cannot be bound as a parameter; it is a plain integer we build.
    tx.execute_batch(&format!("PRAGMA user_version = {version};"))?;
    tx.commit()?;
    Ok(())
}

fn seed_statuses(conn: &mut Connection) -> Result<()> {
    let tx = conn.transaction()?;
    {
        let mut stmt = tx.prepare("INSERT OR IGNORE INTO statuses(name, type) VALUES (?1, ?2)")?;
        for status in Status::ALL {
            stmt.execute(params![status.as_str(), status.status_type().as_str()])?;
        }
    }
    tx.commit()?;
    Ok(())
}

/// Result type for store operations.
pub type Result<T> = std::result::Result<T, Error>;

/// Errors from the store.
#[derive(Debug)]
pub enum Error {
    Sqlite(rusqlite::Error),
    Json(serde_json::Error),
    /// A referenced entity does not exist (the `&str` names its kind).
    NotFound(&'static str),
    /// A precondition failed (e.g. a compare-and-swap lost, or an invalid input).
    Conflict(&'static str),
    /// Adding the edge would create a cycle.
    Cycle,
    /// The graph is sealed and rejects mutation.
    Sealed,
    /// A claimed node cannot be removed until released or closed.
    ClaimedRemoval,
    /// An edge's endpoints are not in the named graph.
    CrossGraph,
    /// A note's topic failed validation (spec-notes).
    InvalidTopic(cog_core::TopicError),
    /// No unused id was found within the nonce/length search.
    IdExhausted,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Sqlite(e) => write!(f, "sqlite: {e}"),
            Error::Json(e) => write!(f, "json: {e}"),
            Error::NotFound(kind) => write!(f, "not found: {kind}"),
            Error::Conflict(why) => write!(f, "conflict: {why}"),
            Error::Cycle => write!(f, "edge would create a cycle"),
            Error::Sealed => write!(f, "graph is sealed"),
            Error::ClaimedRemoval => write!(f, "a claimed node cannot be removed"),
            Error::CrossGraph => write!(f, "edge endpoints are in another graph"),
            Error::InvalidTopic(e) => write!(f, "invalid topic: {e}"),
            Error::IdExhausted => write!(f, "could not allocate a unique id"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Sqlite(e) => Some(e),
            Error::Json(e) => Some(e),
            Error::InvalidTopic(e) => Some(e),
            _ => None,
        }
    }
}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Error::Sqlite(e)
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Json(e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeds_every_status_with_its_type() {
        let store = Store::open_in_memory().unwrap();
        let count: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM statuses", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count as usize, Status::ALL.len());

        for status in Status::ALL {
            let ty: String = store
                .conn
                .query_row(
                    "SELECT type FROM statuses WHERE name = ?1",
                    params![status.as_str()],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(ty, status.status_type().as_str());
        }
    }

    #[test]
    fn migrations_are_idempotent_across_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cog.db");

        let first = Store::open(&path).unwrap();
        let v1: i64 = first
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v1 as usize, MIGRATIONS.len());
        drop(first);

        // Reopening must not re-run migrations or duplicate seeds.
        let second = Store::open(&path).unwrap();
        let v2: i64 = second
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v2, v1);
        let statuses: i64 = second
            .conn
            .query_row("SELECT COUNT(*) FROM statuses", [], |r| r.get(0))
            .unwrap();
        assert_eq!(statuses as usize, Status::ALL.len());
    }

    #[test]
    fn content_check_rejects_invalid_json() {
        let store = Store::open_in_memory().unwrap();
        store
            .conn
            .execute(
                "INSERT INTO graphs(id, name, description, omega_node_id, created_at)
                 VALUES ('g', 'n', 'd', 'omega', 0)",
                [],
            )
            .unwrap();

        let bad = store.conn.execute(
            "INSERT INTO nodes(id, graph_id, content, status, created_at)
             VALUES ('x', 'g', 'not json', 'open', 0)",
            [],
        );
        assert!(bad.is_err(), "json_valid CHECK must reject malformed content");

        let good = store.conn.execute(
            "INSERT INTO nodes(id, graph_id, content, status, created_at)
             VALUES ('x', 'g', '{\"k\":1}', 'open', 0)",
            [],
        );
        assert!(good.is_ok(), "valid JSON content must be accepted");
    }

    #[test]
    fn derivation_views_execute_on_empty_db() {
        // Validates that the recursive-CTE view SQL parses and runs.
        let store = Store::open_in_memory().unwrap();
        for view in [
            "omega_reaching",
            "island_nodes",
            "ready_nodes",
            "graph_primary_status",
            "graph_islands",
        ] {
            let sql = format!("SELECT COUNT(*) FROM {view}");
            let n: i64 = store.conn.query_row(&sql, [], |r| r.get(0)).unwrap();
            assert_eq!(n, 0);
        }
    }
}
