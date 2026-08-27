//! SQLite persistence for the graph substrate. See `docs/specs/spec-storage.md`.
//!
//! This module owns opening the database: connection configuration (WAL,
//! `busy_timeout`, foreign keys), forward-only migrations tracked by
//! `PRAGMA user_version`, and seeding the `statuses` lookup from
//! [`cog_core::Status`]. Mutations and reads build on top.

use std::collections::BTreeSet;
use std::path::Path;

use cog_core::{MAX_MAIL_ENTRY_BYTES, Status};
use rusqlite::{Connection, params};

mod alloc;
mod chat;
mod events;
mod mail;
mod mutate;
mod read;
mod topics;

pub use events::InstallationEventFilter;
pub use read::LogFilter;

/// Ordered, forward-only schema migrations. Index `i` migrates `user_version`
/// from `i` to `i+1`.
const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/0001_init.sql"),
    include_str!("../migrations/0002_prototype.sql"),
    include_str!("../migrations/0003_node_name.sql"),
    include_str!("../migrations/0004_lease.sql"),
    include_str!("../migrations/0005_output.sql"),
    include_str!("../migrations/0006_log_actor_topic.sql"),
    include_str!("../migrations/0007_agent_mail.sql"),
    include_str!("../migrations/0008_topics_mailing_lists.sql"),
    include_str!("../migrations/0009_chat_rename.sql"),
    include_str!("../migrations/0010_installation_events.sql"),
    include_str!("../migrations/0011_delivery_attempts.sql"),
];

/// A handle to an open cog database.
pub struct Store {
    conn: Connection,
    valid_note_topics: Option<BTreeSet<String>>,
    mail_entry_max_bytes: usize,
}

impl Store {
    /// Open (creating if needed) the database at `path`, running any pending
    /// migrations and seeding the status lookup.
    pub fn open(path: impl AsRef<Path>) -> Result<Store> {
        Store::from_connection(Connection::open(path)?, None, MAX_MAIL_ENTRY_BYTES)
    }

    /// Open a database with an optional authoritative allowlist for new note
    /// topics. `None` preserves unrestricted topic writes; `Some(empty)` rejects
    /// every note write. Existing note history and reads are unaffected.
    pub fn open_with_valid_note_topics(
        path: impl AsRef<Path>,
        valid_note_topics: Option<BTreeSet<String>>,
    ) -> Result<Store> {
        Store::from_connection(
            Connection::open(path)?,
            valid_note_topics,
            MAX_MAIL_ENTRY_BYTES,
        )
    }

    /// Open with both note policy and the installation Mail Entry size limit.
    pub fn open_with_options(
        path: impl AsRef<Path>,
        valid_note_topics: Option<BTreeSet<String>>,
        mail_entry_max_bytes: usize,
    ) -> Result<Store> {
        Store::from_connection(
            Connection::open(path)?,
            valid_note_topics,
            mail_entry_max_bytes,
        )
    }

    /// Open a private in-memory database. Primarily for tests.
    pub fn open_in_memory() -> Result<Store> {
        Store::from_connection(Connection::open_in_memory()?, None, MAX_MAIL_ENTRY_BYTES)
    }

    /// Open a private in-memory database with a configured note-topic policy.
    /// Primarily for policy tests.
    pub fn open_in_memory_with_valid_note_topics(
        valid_note_topics: Option<BTreeSet<String>>,
    ) -> Result<Store> {
        Store::from_connection(
            Connection::open_in_memory()?,
            valid_note_topics,
            MAX_MAIL_ENTRY_BYTES,
        )
    }

    fn from_connection(
        mut conn: Connection,
        valid_note_topics: Option<BTreeSet<String>>,
        mail_entry_max_bytes: usize,
    ) -> Result<Store> {
        if mail_entry_max_bytes == 0 {
            return Err(Error::InvalidInput(
                "mail entry maximum bytes must be positive",
            ));
        }
        if let Some(topics) = &valid_note_topics {
            for topic in topics {
                cog_core::validate_topic(topic).map_err(Error::InvalidTopic)?;
            }
        }
        configure(&conn)?;
        migrate(&mut conn)?;
        seed_statuses(&mut conn)?;
        Ok(Store {
            conn,
            valid_note_topics,
            mail_entry_max_bytes,
        })
    }

    /// Apply the base topic-shape rules and this store's configured allowlist.
    pub(crate) fn validate_note_topic(&self, topic: &str) -> Result<()> {
        cog_core::validate_topic(topic).map_err(Error::InvalidTopic)?;
        if let Some(valid_topics) = &self.valid_note_topics
            && !valid_topics.contains(topic)
        {
            return Err(Error::InvalidTopic(cog_core::TopicError::NotAllowed(
                topic.to_owned(),
            )));
        }
        Ok(())
    }

    /// Return the effective valid note topics in deterministic order. `None`
    /// means this store is unrestricted; `Some(empty)` means all note writes are
    /// denied.
    pub fn valid_note_topics(&self) -> Option<Vec<String>> {
        self.valid_note_topics
            .as_ref()
            .map(|topics| topics.iter().cloned().collect())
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
        if version == 6 {
            backfill_object_ids(&tx)?;
        }
        version += 1;
    }
    // user_version cannot be bound as a parameter; it is a plain integer we build.
    tx.execute_batch(&format!("PRAGMA user_version = {version};"))?;
    tx.commit()?;
    Ok(())
}

fn backfill_object_ids(tx: &rusqlite::Transaction<'_>) -> Result<()> {
    let edges: Vec<(String, String, String)> = {
        let mut stmt = tx.prepare("SELECT graph_id, from_id, to_id FROM edges WHERE id IS NULL")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };
    for (graph, from, to) in edges {
        let id = alloc::alloc_edge_id(tx, &graph, &from, &to)?;
        tx.execute(
            "UPDATE edges SET id = ?4 WHERE graph_id = ?1 AND from_id = ?2 AND to_id = ?3",
            params![graph, from, to, id.as_str()],
        )?;
    }

    let logs: Vec<(String, String, i64)> = {
        let mut stmt = tx.prepare(
            "SELECT owner_kind, owner_id, seq FROM log_entries WHERE id IS NULL ORDER BY owner_kind, owner_id, seq",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };
    for (owner_kind, owner_id, seq) in logs {
        let id = alloc::alloc_log_id(tx, &owner_kind, &owner_id, seq)?;
        tx.execute(
            "UPDATE log_entries SET id = ?4 WHERE owner_kind = ?1 AND owner_id = ?2 AND seq = ?3",
            params![owner_kind, owner_id, seq, id.as_str()],
        )?;
    }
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
    /// A hierarchical Topic path/address failed canonical validation.
    InvalidTopicAddress(cog_core::TopicAddressError),
    /// An Agent Address is terminal and cannot participate in new delivery.
    RetiredAddress,
    /// A typed Object Reference kind is not supported by this installation.
    UnsupportedObjectKind(String),
    /// Serialized Mail Entry content exceeds the configured/default limit.
    EntryTooLarge {
        actual: usize,
        max: usize,
    },
    /// Delivery is blocked at a permanent provider rejection.
    DeliveryBlocked(i64),
    /// A caller supplied a value that violates a domain shape constraint.
    InvalidInput(&'static str),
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
            Error::InvalidTopicAddress(e) => write!(f, "invalid Topic address: {e}"),
            Error::RetiredAddress => write!(f, "agent address is retired"),
            Error::UnsupportedObjectKind(kind) => {
                write!(f, "unsupported object kind: {kind}")
            }
            Error::EntryTooLarge { actual, max } => {
                write!(f, "mail entry is {actual} bytes; maximum is {max}")
            }
            Error::DeliveryBlocked(event) => {
                write!(f, "delivery is blocked at event {event}")
            }
            Error::InvalidInput(why) => write!(f, "invalid input: {why}"),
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
            Error::InvalidTopicAddress(e) => Some(e),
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

impl From<cog_core::TopicAddressError> for Error {
    fn from(error: cog_core::TopicAddressError) -> Self {
        Self::InvalidTopicAddress(error)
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
    fn agent_mail_migration_backfills_edge_and_log_ids() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("legacy.db");
        let mut conn = Connection::open(&path).unwrap();
        {
            let tx = conn.transaction().unwrap();
            for migration in &MIGRATIONS[..6] {
                tx.execute_batch(migration).unwrap();
            }
            tx.execute_batch("PRAGMA user_version = 6;").unwrap();
            tx.commit().unwrap();
        }
        seed_statuses(&mut conn).unwrap();
        conn.execute(
            "INSERT INTO graphs(id, name, description, omega_node_id, created_at)
             VALUES ('g', 'legacy', '', 'o', 1)",
            [],
        )
        .unwrap();
        for id in ["n", "o"] {
            conn.execute(
                "INSERT INTO nodes(id, graph_id, name, content, status, created_at)
                 VALUES (?1, 'g', ?1, '{}', 'open', 1)",
                params![id],
            )
            .unwrap();
        }
        conn.execute(
            "INSERT INTO edges(graph_id, from_id, to_id) VALUES ('g', 'n', 'o')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO log_entries(owner_kind, owner_id, seq, at, actor, kind, data)
             VALUES ('graph', 'g', 0, 1, 'legacy', 'created', '{}')",
            [],
        )
        .unwrap();
        drop(conn);

        let store = Store::open(&path).unwrap();
        let edge_id: String = store
            .conn
            .query_row("SELECT id FROM edges", [], |r| r.get(0))
            .unwrap();
        let log_id: String = store
            .conn
            .query_row("SELECT id FROM log_entries", [], |r| r.get(0))
            .unwrap();
        assert!(!edge_id.is_empty());
        assert!(!log_id.is_empty());
        assert_ne!(edge_id, log_id);
    }

    #[test]
    fn topics_migration_preserves_mail_event_ids_and_retags_references() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agent-mail-v7.db");
        let mut conn = Connection::open(&path).unwrap();
        {
            let tx = conn.transaction().unwrap();
            for migration in &MIGRATIONS[..7] {
                tx.execute_batch(migration).unwrap();
            }
            tx.execute_batch("PRAGMA user_version = 7;").unwrap();
            tx.commit().unwrap();
        }
        conn.execute(
            "INSERT INTO agent_addresses(id, name, provider, session_id, cwd, created_at)
             VALUES ('a', 'agent', 'codex', 'session', '/repo', 1)",
            [],
        )
        .unwrap();
        conn.execute("INSERT INTO address_delivery(address_id) VALUES ('a')", [])
            .unwrap();
        conn.execute(
            "INSERT INTO mails(id, name, created_at) VALUES ('m', 'mail', 1)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO mail_participants(mail_id, address_id, ordinal) VALUES ('m', 'a', 0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO mail_entries(event_id, id, mail_id, from_address, at, actor, content)
             VALUES (41, 'e', 'm', 'a', 1, 'actor', '{}')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO object_references(source_entry_id, ordinal, target_kind, target_id)
             VALUES ('e', 0, 'mail', 'm')",
            [],
        )
        .unwrap();
        drop(conn);

        let store = Store::open(&path).unwrap();
        let event: i64 = store
            .conn
            .query_row(
                "SELECT event_id FROM mail_entries WHERE id = 'e'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let source_kind: String = store
            .conn
            .query_row(
                "SELECT source_kind FROM object_references WHERE source_entry_id = 'e'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(event, 41);
        assert_eq!(source_kind, "mail");
    }

    #[test]
    fn chat_migration_preserves_ids_memberships_bindings_references_and_blocks() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mailing-list-v8.db");
        let mut conn = Connection::open(&path).unwrap();
        {
            let tx = conn.transaction().unwrap();
            for migration in &MIGRATIONS[..8] {
                tx.execute_batch(migration).unwrap();
            }
            tx.execute_batch("PRAGMA user_version = 8;").unwrap();
            tx.commit().unwrap();
        }
        conn.execute(
            "INSERT INTO agent_addresses(id, name, provider, session_id, cwd, created_at)
             VALUES ('a', 'agent', 'codex', 'session', '/repo', 1)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO address_delivery(
                 address_id, blocked_event_id, blocked_error, blocked_source_kind,
                 blocked_source_id
             ) VALUES ('a', 41, 'rejected', 'mailing_list', 'c')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO mailing_lists(
                 id, name, creator_address, created_at, created_actor
             ) VALUES ('c', 'legacy chat', 'a', 1, 'actor')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO mailing_list_subscriptions(
                 mailing_list_id, address_id, subscribed_at, cursor_event_id
             ) VALUES ('c', 'a', 2, 40)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO mailing_list_entries(
                 id, event_id, mailing_list_id, from_address, at, actor, content
             ) VALUES ('ce', 41, 'c', 'a', 3, 'actor', '{}')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO topic_bindings(
                 address, target_kind, target_id, created_at, created_actor
             ) VALUES ('project::chat', 'mailing_list', 'c', 1, 'actor')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO object_references(
                 source_kind, source_entry_id, ordinal, target_kind, target_id
             ) VALUES ('mailing_list', 'ce', 0, 'mailing_list_entry', 'ce')",
            [],
        )
        .unwrap();
        drop(conn);

        let store = Store::open(&path).unwrap();
        let chat: (String, String) = store
            .conn
            .query_row("SELECT id, name FROM chats", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        let entry: (String, i64, String) = store
            .conn
            .query_row("SELECT id, event_id, chat_id FROM chat_entries", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .unwrap();
        let membership: (String, String, i64, Option<i64>, i64) = store
            .conn
            .query_row(
                "SELECT chat_id, address_id, joined_at, left_at, cursor_event_id
                 FROM chat_memberships",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .unwrap();
        let binding: (String, String) = store
            .conn
            .query_row(
                "SELECT target_kind, target_id FROM topic_bindings",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        let reference: (String, String) = store
            .conn
            .query_row(
                "SELECT source_kind, target_kind FROM object_references",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        let blocked: (String, String) = store
            .conn
            .query_row(
                "SELECT blocked_source_kind, blocked_source_id FROM address_delivery",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();

        assert_eq!(chat, ("c".into(), "legacy chat".into()));
        assert_eq!(entry, ("ce".into(), 41, "c".into()));
        assert_eq!(membership, ("c".into(), "a".into(), 2, None, 40));
        assert_eq!(binding, ("chat".into(), "c".into()));
        assert_eq!(reference, ("chat".into(), "chat_entry".into()));
        assert_eq!(blocked, ("chat".into(), "c".into()));
    }

    #[test]
    fn delivery_attempt_migration_preserves_existing_cursors() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("delivery-v10.db");
        let mut conn = Connection::open(&path).unwrap();
        {
            let tx = conn.transaction().unwrap();
            for migration in &MIGRATIONS[..10] {
                tx.execute_batch(migration).unwrap();
            }
            tx.execute_batch("PRAGMA user_version = 10;").unwrap();
            tx.commit().unwrap();
        }
        conn.execute(
            "INSERT INTO agent_addresses(id, name, provider, session_id, cwd, created_at)
             VALUES ('a', 'agent', 'codex', 'session', '/repo', 1)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO address_delivery(address_id, cursor_event_id) VALUES ('a', 41)",
            [],
        )
        .unwrap();
        drop(conn);

        let store = Store::open(&path).unwrap();
        let delivery: (i64, Option<i64>, Option<i64>, Option<i64>, Option<i64>) = store
            .conn
            .query_row(
                "SELECT cursor_event_id, pending_since, pending_observed_event_id,
                        deliver_after, offline_since
                 FROM address_delivery WHERE address_id = 'a'",
                [],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                },
            )
            .unwrap();
        assert_eq!(delivery, (41, None, None, None, None));
        let attempts: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM delivery_attempts", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(attempts, 0);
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
        assert!(
            bad.is_err(),
            "json_valid CHECK must reject malformed content"
        );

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
