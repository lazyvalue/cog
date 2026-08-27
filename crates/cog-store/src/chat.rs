//! Durable Chats, membership, sending, and history replay.

use cog_core::{
    Chat, ChatEntry, ChatMembership, HashId, ObjectReference, TopicAddress, TopicTargetKind,
};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

use crate::alloc::{
    alloc_chat_entry_id, alloc_chat_id, append_log, communication_event_high_water,
    next_communication_event_id, now_ns,
};
use crate::mail::{
    ensure_active_address, resolve_object_on, serialize_entry_content, validate_references,
};
use crate::topics::insert_topic_binding;
use crate::{Error, Result, Store};

type ChatEntryTuple = (String, i64, String, String, i64, String, String);

impl Store {
    pub fn create_chat(
        &mut self,
        actor: &str,
        name: &str,
        creator: &HashId,
        addresses: &[TopicAddress],
    ) -> Result<Chat> {
        if name.trim().is_empty() {
            return Err(Error::InvalidInput("Chat name must not be empty"));
        }
        if addresses.is_empty() {
            return Err(Error::InvalidInput(
                "Chat creation requires at least one Topic address",
            ));
        }
        let at = now_ns();
        let tx = self.write_tx()?;
        ensure_active_address(&tx, creator)?;
        let id = alloc_chat_id(&tx, name, creator.as_str(), at)?;
        tx.execute(
            "INSERT INTO chats(id, name, creator_address, created_at, created_actor)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id.as_str(), name, creator.as_str(), at, actor],
        )?;
        for address in addresses {
            insert_topic_binding(&tx, actor, address, TopicTargetKind::Chat, &id, at)?;
        }
        let cursor = communication_event_high_water(&tx)?;
        tx.execute(
            "INSERT INTO chat_memberships(
                 chat_id, address_id, joined_at, cursor_event_id
             ) VALUES (?1, ?2, ?3, ?4)",
            params![id.as_str(), creator.as_str(), at, cursor],
        )?;
        append_log(
            &tx,
            "chat",
            id.as_str(),
            at,
            actor,
            "chat_created",
            None,
            &json!({"creator":creator,"addresses":addresses}),
        )?;
        tx.commit()?;
        Ok(Chat {
            id,
            name: name.to_owned(),
            creator: creator.clone(),
            created_at: at,
            addresses: addresses.to_vec(),
            members: vec![creator.clone()],
            entries: vec![],
        })
    }

    pub fn resolve_chat_locator(&self, locator: &str) -> Result<HashId> {
        self.resolve_locator(locator, TopicTargetKind::Chat, "Chat")
    }

    pub fn get_chat(&self, id: &HashId) -> Result<Option<Chat>> {
        let row: Option<(String, String, String, i64)> = self
            .conn
            .query_row(
                "SELECT id, name, creator_address, created_at FROM chats WHERE id = ?1",
                params![id.as_str()],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;
        let Some((id, name, creator, created_at)) = row else {
            return Ok(None);
        };
        let id = HashId::from_stored(id);
        Ok(Some(Chat {
            addresses: self.chat_addresses(&id)?,
            members: self.chat_members(&id)?,
            entries: self.chat_entries(&id, None, None)?,
            id,
            name,
            creator: HashId::from_stored(creator),
            created_at,
        }))
    }

    pub fn join_chat(
        &mut self,
        actor: &str,
        chat: &HashId,
        address: &HashId,
    ) -> Result<ChatMembership> {
        let at = now_ns();
        let tx = self.write_tx()?;
        ensure_active_address(&tx, address)?;
        ensure_chat(&tx, chat)?;
        let cursor = communication_event_high_water(&tx)?;
        let existing: Option<(i64, Option<i64>, i64)> = tx
            .query_row(
                "SELECT joined_at, left_at, cursor_event_id
                 FROM chat_memberships
                 WHERE chat_id = ?1 AND address_id = ?2",
                params![chat.as_str(), address.as_str()],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        if let Some((joined_at, None, existing_cursor)) = existing {
            tx.commit()?;
            return Ok(ChatMembership {
                chat: chat.clone(),
                address: address.clone(),
                joined_at,
                left_at: None,
                cursor: existing_cursor,
            });
        }
        tx.execute(
            "INSERT INTO chat_memberships(
                 chat_id, address_id, joined_at, left_at, cursor_event_id
             ) VALUES (?1, ?2, ?3, NULL, ?4)
             ON CONFLICT(chat_id, address_id) DO UPDATE SET
                 joined_at = excluded.joined_at,
                 left_at = NULL,
                 cursor_event_id = excluded.cursor_event_id",
            params![chat.as_str(), address.as_str(), at, cursor],
        )?;
        append_log(
            &tx,
            "chat",
            chat.as_str(),
            at,
            actor,
            "chat_joined",
            None,
            &json!({"address":address,"cursor":cursor}),
        )?;
        tx.commit()?;
        Ok(ChatMembership {
            chat: chat.clone(),
            address: address.clone(),
            joined_at: at,
            left_at: None,
            cursor,
        })
    }

    pub fn leave_chat(
        &mut self,
        actor: &str,
        chat: &HashId,
        address: &HashId,
    ) -> Result<ChatMembership> {
        let at = now_ns();
        let tx = self.write_tx()?;
        ensure_chat(&tx, chat)?;
        let existing: Option<(i64, Option<i64>, i64)> = tx
            .query_row(
                "SELECT joined_at, left_at, cursor_event_id
                 FROM chat_memberships
                 WHERE chat_id = ?1 AND address_id = ?2",
                params![chat.as_str(), address.as_str()],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        let Some((joined_at, left_at, cursor)) = existing else {
            return Err(Error::NotFound("Chat membership"));
        };
        if let Some(left_at) = left_at {
            tx.commit()?;
            return Ok(ChatMembership {
                chat: chat.clone(),
                address: address.clone(),
                joined_at,
                left_at: Some(left_at),
                cursor,
            });
        }
        tx.execute(
            "UPDATE chat_memberships SET left_at = ?3
             WHERE chat_id = ?1 AND address_id = ?2",
            params![chat.as_str(), address.as_str(), at],
        )?;
        tx.execute(
            "UPDATE address_delivery SET blocked_event_id = NULL, blocked_error = NULL,
                 blocked_source_kind = NULL, blocked_source_id = NULL,
                 retry_attempt = 0, retry_at = NULL
             WHERE address_id = ?1 AND blocked_source_kind = 'chat'
               AND blocked_source_id = ?2",
            params![address.as_str(), chat.as_str()],
        )?;
        append_log(
            &tx,
            "chat",
            chat.as_str(),
            at,
            actor,
            "chat_left",
            None,
            &json!({"address":address}),
        )?;
        tx.commit()?;
        Ok(ChatMembership {
            chat: chat.clone(),
            address: address.clone(),
            joined_at,
            left_at: Some(at),
            cursor,
        })
    }

    pub fn chat_members(&self, chat: &HashId) -> Result<Vec<HashId>> {
        if !chat_exists(&self.conn, chat)? {
            return Err(Error::NotFound("Chat"));
        }
        let mut stmt = self.conn.prepare(
            "SELECT s.address_id FROM chat_memberships s
             JOIN agent_addresses a ON a.id = s.address_id
             WHERE s.chat_id = ?1 AND s.left_at IS NULL
               AND a.retired_at IS NULL
             ORDER BY s.joined_at, s.address_id",
        )?;
        let rows = stmt.query_map(params![chat.as_str()], |row| row.get::<_, String>(0))?;
        Ok(rows
            .collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter()
            .map(HashId::from_stored)
            .collect())
    }

    pub fn send_chat(
        &mut self,
        actor: &str,
        chat: &HashId,
        from: &HashId,
        content: &Value,
        references: &[ObjectReference],
    ) -> Result<ChatEntry> {
        let content = serialize_entry_content(content, self.mail_entry_max_bytes)?;
        let at = now_ns();
        let tx = self.write_tx()?;
        ensure_active_address(&tx, from)?;
        ensure_chat(&tx, chat)?;
        let member: bool = tx.query_row(
            "SELECT EXISTS(
                 SELECT 1 FROM chat_memberships
                 WHERE chat_id = ?1 AND address_id = ?2 AND left_at IS NULL
             )",
            params![chat.as_str(), from.as_str()],
            |row| row.get(0),
        )?;
        if !member {
            return Err(Error::Conflict("sender is not a Chat member"));
        }
        validate_references(&tx, references)?;
        let event_id = next_communication_event_id(&tx)?;
        let id = alloc_chat_entry_id(&tx, chat.as_str(), from.as_str(), event_id)?;
        tx.execute(
            "INSERT INTO chat_entries(
                 id, event_id, chat_id, from_address, at, actor, content
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                id.as_str(),
                event_id,
                chat.as_str(),
                from.as_str(),
                at,
                actor,
                content
            ],
        )?;
        for (ordinal, reference) in references.iter().enumerate() {
            tx.execute(
                "INSERT INTO object_references(
                     source_kind, source_entry_id, ordinal, target_kind, target_id
                 ) VALUES ('chat', ?1, ?2, ?3, ?4)",
                params![
                    id.as_str(),
                    ordinal as i64,
                    reference.kind,
                    reference.id.as_str()
                ],
            )?;
        }
        append_log(
            &tx,
            "chat",
            chat.as_str(),
            at,
            actor,
            "chat_entry_sent",
            None,
            &json!({"entry":id,"event_id":event_id,"from":from}),
        )?;
        let resolved = references
            .iter()
            .map(|reference| resolve_object_on(&tx, reference))
            .collect::<Result<Vec<_>>>()?;
        tx.commit()?;
        Ok(ChatEntry {
            id,
            event_id,
            chat: chat.clone(),
            from: from.clone(),
            at,
            actor: actor.to_owned(),
            content: serde_json::from_str(&content)?,
            references: resolved,
        })
    }

    pub fn chat_entries(
        &self,
        chat: &HashId,
        since: Option<i64>,
        limit: Option<i64>,
    ) -> Result<Vec<ChatEntry>> {
        if !chat_exists(&self.conn, chat)? {
            return Err(Error::NotFound("Chat"));
        }
        let mut stmt = self.conn.prepare(
            "SELECT id, event_id, chat_id, from_address, at, actor, content
             FROM chat_entries
             WHERE chat_id = ?1 AND event_id > ?2
             ORDER BY event_id LIMIT ?3",
        )?;
        let rows = stmt.query_map(
            params![
                chat.as_str(),
                since.unwrap_or(0),
                limit.unwrap_or(i64::MAX).max(0)
            ],
            chat_entry_tuple,
        )?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter()
            .map(|tuple| self.hydrate_chat_entry(tuple))
            .collect()
    }

    fn hydrate_chat_entry(&self, tuple: ChatEntryTuple) -> Result<ChatEntry> {
        let references = self.chat_references(&tuple.0)?;
        let resolved = references
            .iter()
            .map(|reference| resolve_object_on(&self.conn, reference))
            .collect::<Result<Vec<_>>>()?;
        Ok(ChatEntry {
            id: HashId::from_stored(tuple.0),
            event_id: tuple.1,
            chat: HashId::from_stored(tuple.2),
            from: HashId::from_stored(tuple.3),
            at: tuple.4,
            actor: tuple.5,
            content: serde_json::from_str(&tuple.6)?,
            references: resolved,
        })
    }

    fn chat_references(&self, entry: &str) -> Result<Vec<ObjectReference>> {
        let mut stmt = self.conn.prepare(
            "SELECT target_kind, target_id FROM object_references
             WHERE source_kind = 'chat' AND source_entry_id = ?1
             ORDER BY ordinal",
        )?;
        let rows = stmt.query_map(params![entry], |row| {
            Ok(ObjectReference {
                kind: row.get(0)?,
                id: HashId::from_stored(row.get::<_, String>(1)?),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    fn chat_addresses(&self, chat: &HashId) -> Result<Vec<TopicAddress>> {
        let mut stmt = self.conn.prepare(
            "SELECT address FROM topic_bindings
             WHERE target_kind = 'chat' AND target_id = ?1
               AND tombstoned_at IS NULL ORDER BY address",
        )?;
        let rows = stmt.query_map(params![chat.as_str()], |row| row.get::<_, String>(0))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter()
            .map(|address| address.parse().map_err(Error::from))
            .collect()
    }
}

fn chat_entry_tuple(row: &rusqlite::Row<'_>) -> rusqlite::Result<ChatEntryTuple> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
    ))
}

fn ensure_chat(conn: &rusqlite::Connection, chat: &HashId) -> Result<()> {
    if chat_exists(conn, chat)? {
        Ok(())
    } else {
        Err(Error::NotFound("Chat"))
    }
}

fn chat_exists(conn: &rusqlite::Connection, chat: &HashId) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM chats WHERE id = ?1)",
        params![chat.as_str()],
        |row| row.get(0),
    )?)
}
