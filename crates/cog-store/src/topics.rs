//! Durable hierarchical Topic bindings and typed locator resolution.

use std::str::FromStr;

use cog_core::{
    HashId, ObjectLocator, ReferenceState, TopicAddress, TopicBinding, TopicBindingSummary,
    TopicPath, TopicResolution, TopicTargetKind,
};
use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::Value;

use crate::alloc::{append_installation_event, now_ns};
use crate::{Error, Result, Store};

type TopicBindingRow = (
    String,
    String,
    String,
    i64,
    String,
    Option<i64>,
    Option<String>,
);

impl Store {
    pub fn bind_topic(
        &mut self,
        actor: &str,
        address: &TopicAddress,
        kind: TopicTargetKind,
        object: &HashId,
    ) -> Result<TopicBinding> {
        let at = now_ns();
        let tx = self.write_tx()?;
        ensure_topic_target(&tx, kind, object)?;
        let binding = insert_topic_binding(&tx, actor, address, kind, object, at)?;
        tx.commit()?;
        Ok(binding)
    }

    pub fn remove_topic(&mut self, actor: &str, address: &TopicAddress) -> Result<TopicBinding> {
        let at = now_ns();
        let tx = self.write_tx()?;
        let mut binding =
            topic_binding_on(&tx, address)?.ok_or(Error::NotFound("Topic binding"))?;
        if binding.is_tombstoned() {
            tx.commit()?;
            return Ok(binding);
        }
        tx.execute(
            "UPDATE topic_bindings SET tombstoned_at = ?2, tombstoned_by = ?3 WHERE address = ?1",
            params![address.as_str(), at, actor],
        )?;
        binding.tombstoned_at = Some(at);
        binding.tombstoned_by = Some(actor.to_owned());
        let graph_id = (binding.kind == TopicTargetKind::Graph).then_some(binding.object.as_str());
        append_installation_event(
            &tx,
            at,
            actor,
            "topic_removed",
            "topic_binding",
            address.as_str(),
            graph_id,
            None,
            &[address.as_str().to_owned()],
            &serde_json::json!({"target_kind":binding.kind,"target_id":binding.object}),
        )?;
        tx.commit()?;
        Ok(binding)
    }

    pub fn resolve_topic(&self, address: &TopicAddress) -> Result<TopicResolution> {
        let binding =
            topic_binding_on(&self.conn, address)?.ok_or(Error::NotFound("Topic binding"))?;
        let object = self.topic_target_value(binding.kind, &binding.object)?;
        let state = if binding.is_tombstoned() {
            ReferenceState::Tombstoned
        } else if object.is_some() {
            ReferenceState::Live
        } else {
            ReferenceState::Missing
        };
        Ok(TopicResolution {
            binding,
            state,
            object,
        })
    }

    /// List live Topic bindings, or every live binding when `prefix` is `None`.
    ///
    /// The root query is represented by absence because an empty string is not
    /// a valid persisted [`TopicPath`]. Kind, cursor, and limit filters apply in
    /// either mode.
    pub fn list_topic_bindings(
        &self,
        prefix: Option<&TopicPath>,
        kind: Option<TopicTargetKind>,
        after: Option<&TopicAddress>,
        limit: Option<i64>,
    ) -> Result<Vec<TopicBindingSummary>> {
        let limit = limit.unwrap_or(100).clamp(0, 1_000);
        let (direct, nested) = match prefix {
            Some(prefix) => (
                format!("{}::%", escape_like(prefix.as_str())),
                format!("{}/%", escape_like(prefix.as_str())),
            ),
            None => ("%".to_owned(), "%".to_owned()),
        };
        let after = after.map(TopicAddress::as_str).unwrap_or("");
        let kind = kind.map(|value| value.to_string());
        let mut stmt = self.conn.prepare(
            "SELECT address, target_kind, target_id, created_at
             FROM topic_bindings
             WHERE tombstoned_at IS NULL AND address > ?1
               AND (address LIKE ?2 ESCAPE '\\' OR address LIKE ?3 ESCAPE '\\')
               AND (?4 IS NULL OR target_kind = ?4)
             ORDER BY address LIMIT ?5",
        )?;
        let rows = stmt.query_map(params![after, direct, nested, kind, limit], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
            ))
        })?;
        let raw = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        raw.into_iter()
            .map(|(address, kind, object, created_at)| {
                let kind = TopicTargetKind::from_str(&kind)
                    .map_err(|_| Error::Conflict("unknown stored Topic target kind"))?;
                let object = HashId::from_stored(object);
                let name = topic_target_name(&self.conn, kind, &object)?
                    .ok_or(Error::NotFound("Topic target"))?;
                Ok(TopicBindingSummary {
                    address: TopicAddress::from_str(&address)?,
                    kind,
                    object,
                    name,
                    created_at,
                })
            })
            .collect()
    }

    pub fn resolve_graph_locator(&self, locator: &str) -> Result<HashId> {
        self.resolve_locator(locator, TopicTargetKind::Graph, "graph")
    }

    /// Resolve an ordinary Mail id or a Topic Address that specifically targets
    /// a Bulletin.
    pub fn resolve_mail_locator(&self, locator: &str) -> Result<HashId> {
        match ObjectLocator::from_str(locator)? {
            ObjectLocator::Id(id) => {
                if self.get_mail(&id)?.is_none() {
                    return Err(Error::NotFound("mail"));
                }
                Ok(id)
            }
            ObjectLocator::Topic(address) => {
                self.resolve_locator(address.as_str(), TopicTargetKind::Bulletin, "Bulletin")
            }
        }
    }

    pub(crate) fn resolve_locator(
        &self,
        locator: &str,
        expected: TopicTargetKind,
        object_name: &'static str,
    ) -> Result<HashId> {
        match ObjectLocator::from_str(locator)? {
            ObjectLocator::Id(id) => {
                if topic_target_name(&self.conn, expected, &id)?.is_none() {
                    return Err(Error::NotFound(object_name));
                }
                Ok(id)
            }
            ObjectLocator::Topic(address) => {
                let binding = topic_binding_on(&self.conn, &address)?
                    .ok_or(Error::NotFound("Topic binding"))?;
                if binding.is_tombstoned() {
                    return Err(Error::Conflict("Topic binding is tombstoned"));
                }
                if binding.kind != expected {
                    return Err(Error::Conflict("Topic target kind does not match locator"));
                }
                if topic_target_name(&self.conn, expected, &binding.object)?.is_none() {
                    return Err(Error::NotFound(object_name));
                }
                Ok(binding.object)
            }
        }
    }

    fn topic_target_value(&self, kind: TopicTargetKind, object: &HashId) -> Result<Option<Value>> {
        match kind {
            TopicTargetKind::Graph => Ok(self
                .get_graph(object)?
                .map(serde_json::to_value)
                .transpose()?),
            TopicTargetKind::Bulletin => Ok(self
                .get_mail(object)?
                .map(serde_json::to_value)
                .transpose()?),
            TopicTargetKind::Chat => Ok(self
                .get_chat(object)?
                .map(serde_json::to_value)
                .transpose()?),
        }
    }
}

pub(crate) fn insert_topic_binding(
    tx: &Transaction<'_>,
    actor: &str,
    address: &TopicAddress,
    kind: TopicTargetKind,
    object: &HashId,
    at: i64,
) -> Result<TopicBinding> {
    if let Some(existing) = topic_binding_on(tx, address)? {
        if !existing.is_tombstoned() && existing.kind == kind && existing.object == *object {
            return Ok(existing);
        }
        return Err(Error::Conflict(
            "Topic address is already bound or tombstoned",
        ));
    }
    tx.execute(
        "INSERT INTO topic_bindings(address, target_kind, target_id, created_at, created_actor)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            address.as_str(),
            kind.to_string(),
            object.as_str(),
            at,
            actor
        ],
    )?;
    let graph_id = (kind == TopicTargetKind::Graph).then_some(object.as_str());
    append_installation_event(
        tx,
        at,
        actor,
        "topic_bound",
        "topic_binding",
        address.as_str(),
        graph_id,
        None,
        &[address.as_str().to_owned()],
        &serde_json::json!({"target_kind":kind,"target_id":object}),
    )?;
    Ok(TopicBinding {
        address: address.clone(),
        kind,
        object: object.clone(),
        created_at: at,
        actor: actor.to_owned(),
        tombstoned_at: None,
        tombstoned_by: None,
    })
}

fn topic_binding_on(
    conn: &rusqlite::Connection,
    address: &TopicAddress,
) -> Result<Option<TopicBinding>> {
    let row: Option<TopicBindingRow> = conn
        .query_row(
            "SELECT address, target_kind, target_id, created_at, created_actor,
                    tombstoned_at, tombstoned_by
             FROM topic_bindings WHERE address = ?1",
            params![address.as_str()],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                ))
            },
        )
        .optional()?;
    row.map(
        |(address, kind, object, created_at, actor, tombstoned_at, tombstoned_by)| {
            Ok(TopicBinding {
                address: TopicAddress::from_str(&address)?,
                kind: TopicTargetKind::from_str(&kind)
                    .map_err(|_| Error::Conflict("unknown stored Topic target kind"))?,
                object: HashId::from_stored(object),
                created_at,
                actor,
                tombstoned_at,
                tombstoned_by,
            })
        },
    )
    .transpose()
}

fn ensure_topic_target(
    conn: &rusqlite::Connection,
    kind: TopicTargetKind,
    object: &HashId,
) -> Result<()> {
    match topic_target_name(conn, kind, object)? {
        Some(_) => Ok(()),
        None if kind == TopicTargetKind::Bulletin => {
            let exists: bool = conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM mails WHERE id = ?1)",
                params![object.as_str()],
                |row| row.get(0),
            )?;
            if exists {
                Err(Error::Conflict("Topic target Mail is not a Bulletin"))
            } else {
                Err(Error::NotFound("Topic target"))
            }
        }
        None => Err(Error::NotFound("Topic target")),
    }
}

fn topic_target_name(
    conn: &rusqlite::Connection,
    kind: TopicTargetKind,
    object: &HashId,
) -> Result<Option<String>> {
    let result = match kind {
        TopicTargetKind::Graph => conn
            .query_row(
                "SELECT name FROM graphs WHERE id = ?1",
                params![object.as_str()],
                |row| row.get(0),
            )
            .optional()?,
        TopicTargetKind::Bulletin => conn
            .query_row(
                "SELECT m.name FROM mails m WHERE m.id = ?1
                 AND (SELECT COUNT(*) FROM mail_participants p WHERE p.mail_id = m.id) = 1",
                params![object.as_str()],
                |row| row.get(0),
            )
            .optional()?,
        TopicTargetKind::Chat => conn
            .query_row(
                "SELECT name FROM chats WHERE id = ?1",
                params![object.as_str()],
                |row| row.get(0),
            )
            .optional()?,
    };
    Ok(result)
}

fn escape_like(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}
