//! Durable Agent Address, Mail, reference, presence, and delivery operations.

use std::collections::{BTreeMap, BTreeSet};

use cog_core::{
    AddressDeliveryStatus, AgentAddress, CommunicationSource, CommunicationSourceKind, CursorOwner,
    DeliveryAttempt, DeliveryItem, DeliveryPlan, DeliveryState, DeliveryWindow, HashId, Mail,
    MailEntry, MailFeedEntry, MailSummary, ObjectReference, Presence, Provider, ReferenceState,
    ResolvedReference, TopicAddress, TopicTargetKind,
};
use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::{Value, json};

use crate::alloc::{
    alloc_address_id, alloc_mail_entry_id, alloc_mail_id, append_installation_event, append_log,
    next_communication_event_id, now_ns,
};
use crate::topics::insert_topic_binding;
use crate::{Error, Result, Store};

impl Store {
    pub fn register_address(
        &mut self,
        actor: &str,
        name: &str,
        provider: Provider,
        session: &str,
        cwd: &str,
    ) -> Result<AgentAddress> {
        if name.trim().is_empty() {
            return Err(Error::InvalidInput("address name must not be empty"));
        }
        if session.trim().is_empty() {
            return Err(Error::InvalidInput("provider session must not be empty"));
        }
        if cwd.trim().is_empty() {
            return Err(Error::InvalidInput("working directory must not be empty"));
        }
        let at = now_ns();
        let tx = self.write_tx()?;
        let existing = tx
            .query_row(
                "SELECT id, name, provider, session_id, cwd, created_at, retired_at, retired_reason
                 FROM agent_addresses WHERE provider = ?1 AND session_id = ?2",
                params![provider.to_string(), session],
                address_row,
            )
            .optional()?;
        if let Some(address) = existing {
            if address.is_retired() {
                return Err(Error::RetiredAddress);
            }
            if address.name != name || address.cwd != cwd {
                return Err(Error::Conflict(
                    "provider session is already bound with different metadata",
                ));
            }
            tx.commit()?;
            return Ok(address);
        }
        let id = alloc_address_id(&tx, name, &provider.to_string(), session, at)?;
        tx.execute(
            "INSERT INTO agent_addresses(id, name, provider, session_id, cwd, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![id.as_str(), name, provider.to_string(), session, cwd, at],
        )?;
        tx.execute(
            "INSERT INTO address_delivery(address_id, cursor_event_id) VALUES (?1, 0)",
            params![id.as_str()],
        )?;
        append_log(
            &tx,
            "agent_address",
            id.as_str(),
            at,
            actor,
            "address_registered",
            None,
            &json!({"provider": provider, "session": session, "cwd": cwd}),
        )?;
        tx.commit()?;
        Ok(AgentAddress {
            id,
            name: name.to_owned(),
            provider,
            session: session.to_owned(),
            cwd: cwd.to_owned(),
            created_at: at,
            retired_at: None,
            retired_reason: None,
        })
    }

    pub fn get_address(&self, id: &HashId) -> Result<Option<AgentAddress>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, name, provider, session_id, cwd, created_at, retired_at, retired_reason
                 FROM agent_addresses WHERE id = ?1",
                params![id.as_str()],
                address_row,
            )
            .optional()?)
    }

    pub fn list_addresses(&self) -> Result<Vec<AgentAddress>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, provider, session_id, cwd, created_at, retired_at, retired_reason
             FROM agent_addresses ORDER BY created_at, id",
        )?;
        let rows = stmt.query_map([], address_row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn retire_address(&mut self, actor: &str, address: &HashId, reason: &str) -> Result<()> {
        let at = now_ns();
        let tx = self.write_tx()?;
        let changed = tx.execute(
            "UPDATE agent_addresses SET retired_at = ?2, retired_reason = ?3
             WHERE id = ?1 AND retired_at IS NULL",
            params![address.as_str(), at, reason],
        )?;
        if changed == 0 {
            let exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM agent_addresses WHERE id = ?1)",
                params![address.as_str()],
                |r| r.get(0),
            )?;
            if !exists {
                return Err(Error::NotFound("agent address"));
            }
            return Ok(());
        }
        tx.execute(
            "DELETE FROM address_presence WHERE address_id = ?1",
            params![address.as_str()],
        )?;
        append_log(
            &tx,
            "agent_address",
            address.as_str(),
            at,
            actor,
            "address_retired",
            None,
            &json!({"reason": reason}),
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn create_mail(
        &mut self,
        actor: &str,
        name: &str,
        from: &HashId,
        to: &[HashId],
        content: &Value,
        references: &[ObjectReference],
    ) -> Result<Mail> {
        self.create_mail_with_topics(actor, name, from, to, content, references, &[])
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_mail_with_topics(
        &mut self,
        actor: &str,
        name: &str,
        from: &HashId,
        to: &[HashId],
        content: &Value,
        references: &[ObjectReference],
        topics: &[TopicAddress],
    ) -> Result<Mail> {
        if name.trim().is_empty() {
            return Err(Error::InvalidInput("mail name must not be empty"));
        }
        let content = serialize_entry_content(content, self.mail_entry_max_bytes)?;
        let at = now_ns();
        let tx = self.write_tx()?;
        if !topics.is_empty() && !to.is_empty() {
            return Err(Error::Conflict("only Bulletins may have Topic bindings"));
        }
        ensure_active_address(&tx, from)?;
        let mut seen = BTreeSet::new();
        seen.insert(from.as_str().to_owned());
        for recipient in to {
            if !seen.insert(recipient.as_str().to_owned()) {
                return Err(Error::InvalidInput(
                    "from and to addresses must be distinct",
                ));
            }
            ensure_active_address(&tx, recipient)?;
        }
        validate_references(&tx, references)?;
        let mail_id = alloc_mail_id(&tx, name, from.as_str(), at)?;
        tx.execute(
            "INSERT INTO mails(id, name, created_at) VALUES (?1, ?2, ?3)",
            params![mail_id.as_str(), name, at],
        )?;
        tx.execute(
            "INSERT INTO mail_participants(mail_id, address_id, ordinal) VALUES (?1, ?2, 0)",
            params![mail_id.as_str(), from.as_str()],
        )?;
        for (index, recipient) in to.iter().enumerate() {
            tx.execute(
                "INSERT INTO mail_participants(mail_id, address_id, ordinal) VALUES (?1, ?2, ?3)",
                params![mail_id.as_str(), recipient.as_str(), index as i64 + 1],
            )?;
        }
        let entry = insert_mail_entry(&tx, actor, &mail_id, from, at, &content, references)?;
        for address in topics {
            insert_topic_binding(&tx, actor, address, TopicTargetKind::Bulletin, &mail_id, at)?;
        }
        tx.commit()?;
        let mut participants = Vec::with_capacity(to.len() + 1);
        participants.push(from.clone());
        participants.extend_from_slice(to);
        Ok(Mail {
            id: mail_id,
            name: name.to_owned(),
            participants,
            entries: vec![entry],
            created_at: at,
        })
    }

    pub fn add_mail_entry(
        &mut self,
        actor: &str,
        mail: &HashId,
        from: &HashId,
        content: &Value,
        references: &[ObjectReference],
    ) -> Result<MailEntry> {
        let content = serialize_entry_content(content, self.mail_entry_max_bytes)?;
        let at = now_ns();
        let tx = self.write_tx()?;
        ensure_active_address(&tx, from)?;
        let participant: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM mail_participants WHERE mail_id = ?1 AND address_id = ?2)",
            params![mail.as_str(), from.as_str()],
            |r| r.get(0),
        )?;
        if !participant {
            let exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM mails WHERE id = ?1)",
                params![mail.as_str()],
                |r| r.get(0),
            )?;
            return if exists {
                Err(Error::Conflict("sender is not a mail participant"))
            } else {
                Err(Error::NotFound("mail"))
            };
        }
        validate_references(&tx, references)?;
        let entry = insert_mail_entry(&tx, actor, mail, from, at, &content, references)?;
        tx.commit()?;
        Ok(entry)
    }

    pub fn get_mail(&self, id: &HashId) -> Result<Option<Mail>> {
        let row: Option<(String, String, i64)> = self
            .conn
            .query_row(
                "SELECT id, name, created_at FROM mails WHERE id = ?1",
                params![id.as_str()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((id, name, created_at)) = row else {
            return Ok(None);
        };
        let participants = self.mail_participants(&HashId::from_stored(&id))?;
        let entries = self.mail_entries(&HashId::from_stored(&id))?;
        Ok(Some(Mail {
            id: HashId::from_stored(id),
            name,
            participants,
            entries,
            created_at,
        }))
    }

    pub fn list_mails(&self) -> Result<Vec<MailSummary>> {
        let mut stmt = self.conn.prepare(
            "SELECT m.id, m.name, m.created_at, MAX(e.event_id), COUNT(DISTINCT p.address_id)
             FROM mails m JOIN mail_entries e ON e.mail_id = m.id
             JOIN mail_participants p ON p.mail_id = m.id
             GROUP BY m.id ORDER BY m.created_at, m.id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, name, created_at, latest_event_id, count) = row?;
            let id = HashId::from_stored(id);
            out.push(MailSummary {
                participants: self.mail_participants(&id)?,
                id,
                name,
                created_at,
                latest_event_id,
                bulletin: count == 1,
            });
        }
        Ok(out)
    }

    pub fn mail_inbox(
        &self,
        address: &HashId,
        since: Option<i64>,
        limit: Option<i64>,
    ) -> Result<Vec<MailFeedEntry>> {
        if self.get_address(address)?.is_none() {
            return Err(Error::NotFound("agent address"));
        }
        self.read_mail_feed(
            "JOIN mail_participants p ON p.mail_id = e.mail_id AND p.address_id = ?1
             WHERE e.from_address <> ?1 AND e.event_id > ?2",
            address.as_str(),
            since.unwrap_or(0),
            limit,
        )
    }

    pub fn mail_bulletins(
        &self,
        since: Option<i64>,
        limit: Option<i64>,
    ) -> Result<Vec<MailFeedEntry>> {
        self.read_mail_feed(
            "WHERE e.event_id > ?2 AND (SELECT COUNT(*) FROM mail_participants p WHERE p.mail_id = e.mail_id) = 1",
            "",
            since.unwrap_or(0),
            limit,
        )
    }

    pub fn pending_delivery(
        &self,
        address: &HashId,
        limit: Option<i64>,
    ) -> Result<Vec<DeliveryItem>> {
        let status = self.address_delivery_status(address)?;
        if let Some(event) = status.blocked_event_id {
            return Err(Error::DeliveryBlocked(event));
        }
        if self.get_address(address)?.is_some_and(|a| a.is_retired()) {
            return Err(Error::RetiredAddress);
        }
        let mut stmt = self.conn.prepare(
            "SELECT event_id, source_kind, source_id, source_name, from_address, content
             FROM (
                 SELECT e.event_id, 'mail' AS source_kind, m.id AS source_id,
                        m.name AS source_name, e.from_address, e.content
                 FROM mail_entries e JOIN mails m ON m.id = e.mail_id
                 JOIN mail_participants p ON p.mail_id = e.mail_id AND p.address_id = ?1
                 WHERE e.from_address <> ?1 AND e.event_id > ?2
                 UNION ALL
                 SELECT e.event_id, 'chat' AS source_kind, c.id AS source_id,
                        c.name AS source_name, e.from_address, e.content
                 FROM chat_entries e
                 JOIN chats c ON c.id = e.chat_id
                 JOIN chat_memberships s
                   ON s.chat_id = e.chat_id AND s.address_id = ?1
                 WHERE s.left_at IS NULL AND e.from_address <> ?1
                   AND e.event_id > s.cursor_event_id
             ) ORDER BY event_id LIMIT ?3",
        )?;
        let rows = stmt.query_map(
            params![
                address.as_str(),
                status.cursor,
                limit.unwrap_or(i64::MAX).max(0)
            ],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                ))
            },
        )?;
        let mut out = Vec::new();
        for row in rows {
            let (event_id, source_kind, source_id, source_name, from, content) = row?;
            let (kind, cursor) = if source_kind == "mail" {
                (CommunicationSourceKind::Mail, CursorOwner::AddressMail)
            } else {
                let id = HashId::from_stored(source_id.clone());
                (CommunicationSourceKind::Chat, CursorOwner::Chat(id))
            };
            out.push(DeliveryItem {
                event_id,
                source: CommunicationSource {
                    kind,
                    id: HashId::from_stored(source_id),
                    name: source_name,
                },
                cursor,
                from: HashId::from_stored(from),
                content: serde_json::from_str(&content)?,
            });
        }
        Ok(out)
    }

    /// Observe the current pending high-water mark and open or extend the
    /// address's durable coalescing window. Re-observing the same high-water is
    /// idempotent and never moves the deadline.
    pub fn observe_delivery_window(
        &mut self,
        actor: &str,
        address: &HashId,
        pending_through: i64,
        observed_at: i64,
        coalesce_ns: i64,
        max_delay_ns: i64,
    ) -> Result<DeliveryWindow> {
        if pending_through <= 0 || coalesce_ns <= 0 || max_delay_ns < coalesce_ns {
            return Err(Error::InvalidInput("invalid delivery coalescing window"));
        }
        let tx = self.write_tx()?;
        ensure_active_address(&tx, address)?;
        let existing: (Option<i64>, Option<i64>, Option<i64>) = tx.query_row(
            "SELECT pending_since, pending_observed_event_id, deliver_after
             FROM address_delivery WHERE address_id = ?1",
            params![address.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        let (pending_since, observed, deliver_after, changed, kind) = match existing {
            (Some(since), Some(high), Some(due)) if pending_through <= high => {
                (since, high, due, false, "delivery_coalescing_observed")
            }
            (Some(since), Some(_), Some(_)) => {
                let due = observed_at
                    .saturating_add(coalesce_ns)
                    .min(since.saturating_add(max_delay_ns));
                (
                    since,
                    pending_through,
                    due,
                    true,
                    "delivery_coalescing_extended",
                )
            }
            _ => (
                observed_at,
                pending_through,
                observed_at.saturating_add(coalesce_ns),
                true,
                "delivery_coalescing_started",
            ),
        };
        if changed {
            tx.execute(
                "UPDATE address_delivery
                 SET pending_since = ?2, pending_observed_event_id = ?3, deliver_after = ?4
                 WHERE address_id = ?1",
                params![address.as_str(), pending_since, observed, deliver_after],
            )?;
            append_log(
                &tx,
                "agent_address",
                address.as_str(),
                observed_at,
                actor,
                kind,
                None,
                &json!({"pending_since":pending_since,"pending_through":observed,
                    "deliver_after":deliver_after}),
            )?;
        }
        tx.commit()?;
        Ok(DeliveryWindow {
            pending_since,
            pending_through: observed,
            deliver_after,
        })
    }

    /// Clear stale coalescing state after the queue becomes empty.
    pub fn clear_delivery_window(&mut self, actor: &str, address: &HashId) -> Result<()> {
        let at = now_ns();
        let tx = self.write_tx()?;
        ensure_active_address(&tx, address)?;
        let changed = tx.execute(
            "UPDATE address_delivery
             SET pending_since = NULL, pending_observed_event_id = NULL, deliver_after = NULL
             WHERE address_id = ?1 AND pending_since IS NOT NULL",
            params![address.as_str()],
        )?;
        if changed > 0 {
            append_log(
                &tx,
                "agent_address",
                address.as_str(),
                at,
                actor,
                "delivery_coalescing_cleared",
                None,
                &json!({}),
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Persist the exact provider batch before any external submission.
    pub fn begin_delivery_attempt(
        &mut self,
        actor: &str,
        address: &HashId,
        plan: &DeliveryPlan,
    ) -> Result<DeliveryAttempt> {
        let at = now_ns();
        let tx = self.write_tx()?;
        ensure_active_address(&tx, address)?;
        let advances = serialize_advances(&plan.advances);
        tx.execute(
            "INSERT INTO delivery_attempts(
                 address_id, state, submitted_at, first_event_id, highest_event_id,
                 entry_count, provider_input, advances
             ) VALUES (?1, 'in_flight', ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                address.as_str(),
                at,
                plan.batch.first_event_id,
                plan.batch.highest_event_id,
                plan.batch.count as i64,
                plan.batch.text,
                advances.to_string(),
            ],
        )?;
        let id = tx.last_insert_rowid();
        append_log(
            &tx,
            "agent_address",
            address.as_str(),
            at,
            actor,
            "delivery_attempt_started",
            None,
            &json!({"attempt":id,"first_event_id":plan.batch.first_event_id,
                "highest_event_id":plan.batch.highest_event_id,"entry_count":plan.batch.count}),
        )?;
        tx.commit()?;
        Ok(DeliveryAttempt {
            id,
            submitted_at: at,
            finished_at: None,
            first_event_id: plan.batch.first_event_id,
            highest_event_id: plan.batch.highest_event_id,
            entry_count: plan.batch.count,
            error: None,
        })
    }

    /// Mark one provider turn complete and atomically advance every Mail/Chat
    /// cursor captured by the attempt.
    pub fn complete_delivery_attempt(
        &mut self,
        actor: &str,
        address: &HashId,
        attempt_id: i64,
    ) -> Result<()> {
        let at = now_ns();
        let tx = self.write_tx()?;
        ensure_active_address(&tx, address)?;
        let row: Option<(String, String, i64)> = tx
            .query_row(
                "SELECT state, advances, highest_event_id FROM delivery_attempts
                 WHERE id = ?1 AND address_id = ?2",
                params![attempt_id, address.as_str()],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        let Some((state, advances, highest_event_id)) = row else {
            return Err(Error::NotFound("delivery attempt"));
        };
        if state == "completed" {
            tx.commit()?;
            return Ok(());
        }
        if state != "in_flight" {
            return Err(Error::Conflict("delivery attempt is not in flight"));
        }
        let advances: Value = serde_json::from_str(&advances)?;
        apply_serialized_advances(&tx, address, &advances)?;
        tx.execute(
            "UPDATE delivery_attempts
             SET state = 'completed', finished_at = ?2 WHERE id = ?1",
            params![attempt_id, at],
        )?;
        tx.execute(
            "UPDATE address_delivery
             SET retry_attempt = 0, retry_at = NULL, pending_since = NULL,
                 pending_observed_event_id = NULL, deliver_after = NULL
             WHERE address_id = ?1",
            params![address.as_str()],
        )?;
        append_log(
            &tx,
            "agent_address",
            address.as_str(),
            at,
            actor,
            "delivery_completed",
            None,
            &json!({"attempt":attempt_id,"highest_event_id":highest_event_id}),
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Finish an attempt without cursor movement. Normal retry/block handling
    /// follows in a separate audited mutation.
    pub fn fail_delivery_attempt(
        &mut self,
        actor: &str,
        address: &HashId,
        attempt_id: i64,
        error: &str,
    ) -> Result<()> {
        let at = now_ns();
        let tx = self.write_tx()?;
        ensure_active_address(&tx, address)?;
        let changed = tx.execute(
            "UPDATE delivery_attempts
             SET state = 'failed', finished_at = ?3, error = ?4
             WHERE id = ?1 AND address_id = ?2 AND state = 'in_flight'",
            params![attempt_id, address.as_str(), at, error],
        )?;
        if changed == 0 {
            return Err(Error::Conflict("delivery attempt is not in flight"));
        }
        append_log(
            &tx,
            "agent_address",
            address.as_str(),
            at,
            actor,
            "delivery_attempt_failed",
            None,
            &json!({"attempt":attempt_id,"error":error}),
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Broker restart recovery: submitted provider work has unknown outcome, so
    /// preserve cursors and make it retryable with stable event ids.
    pub fn recover_inflight_delivery_attempts(&mut self, actor: &str) -> Result<usize> {
        let at = now_ns();
        let tx = self.write_tx()?;
        let attempts: Vec<(i64, String)> = {
            let mut stmt = tx.prepare(
                "SELECT id, address_id FROM delivery_attempts
                 WHERE state = 'in_flight' ORDER BY id",
            )?;
            stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        for (id, address) in &attempts {
            tx.execute(
                "UPDATE delivery_attempts SET state = 'failed', finished_at = ?2,
                     error = 'broker restarted before provider completion'
                 WHERE id = ?1",
                params![id, at],
            )?;
            append_log(
                &tx,
                "agent_address",
                address,
                at,
                actor,
                "delivery_attempt_failed",
                None,
                &json!({"attempt":id,"error":"broker restarted before provider completion"}),
            )?;
        }
        tx.commit()?;
        Ok(attempts.len())
    }

    pub fn acquire_presence(
        &mut self,
        actor: &str,
        address: &HashId,
        broker_instance: &str,
        lease_expires_at: i64,
    ) -> Result<()> {
        let at = now_ns();
        let tx = self.write_tx()?;
        ensure_active_address(&tx, address)?;
        let was_online: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM address_presence WHERE address_id = ?1 AND lease_expires_at > ?2)",
            params![address.as_str(), at],
            |r| r.get(0),
        )?;
        tx.execute(
            "INSERT INTO address_presence(address_id, broker_instance, lease_expires_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(address_id) DO UPDATE SET broker_instance = excluded.broker_instance,
             lease_expires_at = excluded.lease_expires_at",
            params![address.as_str(), broker_instance, lease_expires_at],
        )?;
        tx.execute(
            "UPDATE address_delivery SET offline_since = NULL WHERE address_id = ?1",
            params![address.as_str()],
        )?;
        if !was_online {
            append_log(
                &tx,
                "agent_address",
                address.as_str(),
                at,
                actor,
                "presence_online",
                None,
                &json!({"broker_instance": broker_instance}),
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn renew_presence(
        &mut self,
        address: &HashId,
        broker_instance: &str,
        lease_expires_at: i64,
    ) -> Result<()> {
        let changed = self.conn.execute(
            "UPDATE address_presence SET lease_expires_at = ?3
             WHERE address_id = ?1 AND broker_instance = ?2",
            params![address.as_str(), broker_instance, lease_expires_at],
        )?;
        if changed == 0 {
            return Err(Error::Conflict(
                "presence lease is not owned by broker instance",
            ));
        }
        Ok(())
    }

    pub fn release_presence(
        &mut self,
        actor: &str,
        address: &HashId,
        broker_instance: &str,
    ) -> Result<()> {
        let at = now_ns();
        let tx = self.write_tx()?;
        let changed = tx.execute(
            "DELETE FROM address_presence WHERE address_id = ?1 AND broker_instance = ?2",
            params![address.as_str(), broker_instance],
        )?;
        if changed > 0 {
            append_log(
                &tx,
                "agent_address",
                address.as_str(),
                at,
                actor,
                "presence_offline",
                None,
                &json!({}),
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn invalidate_old_presence(&mut self, actor: &str, broker_instance: &str) -> Result<usize> {
        let at = now_ns();
        let tx = self.write_tx()?;
        let addresses: Vec<String> = {
            let mut stmt =
                tx.prepare("SELECT address_id FROM address_presence WHERE broker_instance <> ?1")?;
            let rows = stmt.query_map(params![broker_instance], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        for address in &addresses {
            tx.execute(
                "DELETE FROM address_presence WHERE address_id = ?1",
                params![address],
            )?;
            append_log(
                &tx,
                "agent_address",
                address,
                at,
                actor,
                "presence_offline",
                None,
                &json!({"reason":"broker_restart"}),
            )?;
        }
        tx.commit()?;
        Ok(addresses.len())
    }

    /// Retire active addresses whose provider route has remained failed/offline
    /// since at least `cutoff`. Mere registration or idle time does not qualify.
    pub fn retire_offline_before(&mut self, actor: &str, cutoff: i64) -> Result<Vec<HashId>> {
        let now = now_ns();
        let ids: Vec<HashId> = {
            let mut stmt = self.conn.prepare(
                "SELECT a.id FROM agent_addresses a
                 JOIN address_delivery d ON d.address_id = a.id
                 WHERE a.retired_at IS NULL
                 AND NOT EXISTS (
                    SELECT 1 FROM address_presence p
                    WHERE p.address_id = a.id AND p.lease_expires_at > ?1
                 )
                 AND d.offline_since IS NOT NULL AND d.offline_since <= ?2
                 ORDER BY a.created_at, a.id",
            )?;
            let rows = stmt.query_map(params![now, cutoff], |r| r.get::<_, String>(0))?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
                .into_iter()
                .map(HashId::from_stored)
                .collect()
        };
        for id in &ids {
            self.retire_address(actor, id, "offline grace elapsed")?;
        }
        Ok(ids)
    }

    pub fn address_delivery_status(&self, address: &HashId) -> Result<AddressDeliveryStatus> {
        let retired = self
            .get_address(address)?
            .ok_or(Error::NotFound("agent address"))?
            .is_retired();
        let now = now_ns();
        let presence_row: Option<i64> = self
            .conn
            .query_row(
                "SELECT lease_expires_at FROM address_presence WHERE address_id = ?1",
                params![address.as_str()],
                |r| r.get(0),
            )
            .optional()?;
        let row = self.conn.query_row(
            "SELECT cursor_event_id, retry_attempt, retry_at, blocked_event_id, blocked_error,
                    offline_since, pending_since, pending_observed_event_id, deliver_after
             FROM address_delivery WHERE address_id = ?1",
            params![address.as_str()],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, Option<i64>>(2)?,
                    r.get::<_, Option<i64>>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, Option<i64>>(5)?,
                    r.get::<_, Option<i64>>(6)?,
                    r.get::<_, Option<i64>>(7)?,
                    r.get::<_, Option<i64>>(8)?,
                ))
            },
        )?;
        let attempt = self
            .conn
            .query_row(
                "SELECT id, submitted_at, finished_at, first_event_id, highest_event_id,
                        entry_count, error
                 FROM delivery_attempts
                 WHERE address_id = ?1 AND state = 'in_flight' ORDER BY id DESC LIMIT 1",
                params![address.as_str()],
                |row| {
                    Ok(DeliveryAttempt {
                        id: row.get(0)?,
                        submitted_at: row.get(1)?,
                        finished_at: row.get(2)?,
                        first_event_id: row.get(3)?,
                        highest_event_id: row.get(4)?,
                        entry_count: row.get::<_, i64>(5)?.max(0) as usize,
                        error: row.get(6)?,
                    })
                },
            )
            .optional()?;
        let state = if row.3.is_some() {
            DeliveryState::Blocked
        } else if row.2.is_some_and(|retry_at| retry_at > now) {
            DeliveryState::RetryWait
        } else if attempt.is_some() {
            DeliveryState::InFlight
        } else if row.6.is_some() {
            DeliveryState::Coalescing
        } else {
            DeliveryState::Ready
        };
        Ok(AddressDeliveryStatus {
            address: address.clone(),
            presence: if !retired && presence_row.is_some_and(|lease| lease > now) {
                Presence::Online
            } else {
                Presence::Offline
            },
            lease_expires_at: presence_row,
            cursor: row.0,
            state,
            retry_attempt: row.1.max(0) as u32,
            retry_at: row.2,
            blocked_event_id: row.3,
            blocked_error: row.4,
            offline_since: row.5,
            window: match (row.6, row.7, row.8) {
                (Some(pending_since), Some(pending_through), Some(deliver_after)) => {
                    Some(DeliveryWindow {
                        pending_since,
                        pending_through,
                        deliver_after,
                    })
                }
                _ => None,
            },
            attempt,
        })
    }

    pub fn advance_delivery(&mut self, actor: &str, address: &HashId, event_id: i64) -> Result<()> {
        let mut advances = BTreeMap::new();
        advances.insert(CursorOwner::AddressMail, event_id);
        self.advance_delivery_plan(actor, address, &advances)
    }

    pub fn advance_delivery_plan(
        &mut self,
        actor: &str,
        address: &HashId,
        advances: &BTreeMap<CursorOwner, i64>,
    ) -> Result<()> {
        self.update_delivery(actor, address, "delivery_advanced", |tx| {
            let blocked: Option<i64> = tx.query_row(
                "SELECT blocked_event_id FROM address_delivery WHERE address_id = ?1",
                params![address.as_str()],
                |r| r.get(0),
            )?;
            if let Some(blocked) = blocked {
                return Err(Error::DeliveryBlocked(blocked));
            }
            apply_cursor_advances(tx, address, advances)?;
            tx.execute(
                "UPDATE address_delivery SET retry_attempt = 0, retry_at = NULL
                 WHERE address_id = ?1",
                params![address.as_str()],
            )?;
            Ok(json!({"advances":advances.len()}))
        })
    }

    pub fn schedule_delivery_retry(
        &mut self,
        actor: &str,
        address: &HashId,
        retry_at: i64,
        error: &str,
    ) -> Result<()> {
        self.update_delivery(actor, address, "delivery_retry_scheduled", |tx| {
            tx.execute(
                "UPDATE address_delivery SET retry_attempt = retry_attempt + 1, retry_at = ?2,
                     offline_since = COALESCE(offline_since, ?3)
                 WHERE address_id = ?1 AND blocked_event_id IS NULL",
                params![address.as_str(), retry_at, now_ns()],
            )?;
            Ok(json!({"retry_at":retry_at,"error":error}))
        })
    }

    pub fn block_delivery(
        &mut self,
        actor: &str,
        address: &HashId,
        event_id: i64,
        error: &str,
    ) -> Result<()> {
        self.block_delivery_source(actor, address, event_id, &CursorOwner::AddressMail, error)
    }

    pub fn block_delivery_source(
        &mut self,
        actor: &str,
        address: &HashId,
        event_id: i64,
        owner: &CursorOwner,
        error: &str,
    ) -> Result<()> {
        self.update_delivery(actor, address, "delivery_blocked", |tx| {
            let (source_kind, source_id) = match owner {
                CursorOwner::AddressMail => ("mail", None),
                CursorOwner::Chat(id) => ("chat", Some(id.as_str())),
            };
            tx.execute(
                "UPDATE address_delivery SET blocked_event_id = ?2, blocked_error = ?3,
                 blocked_source_kind = ?4, blocked_source_id = ?5, retry_at = NULL
                 WHERE address_id = ?1",
                params![address.as_str(), event_id, error, source_kind, source_id],
            )?;
            Ok(json!({"event_id":event_id,"source_kind":source_kind,
                "source_id":source_id,"error":error}))
        })
    }

    pub fn retry_delivery(&mut self, actor: &str, address: &HashId) -> Result<()> {
        self.update_delivery(actor, address, "delivery_retry_requested", |tx| {
            tx.execute(
                "UPDATE address_delivery SET blocked_event_id = NULL, blocked_error = NULL,
                 blocked_source_kind = NULL, blocked_source_id = NULL,
                 retry_attempt = 0, retry_at = NULL WHERE address_id = ?1",
                params![address.as_str()],
            )?;
            Ok(json!({}))
        })
    }

    pub fn skip_delivery(&mut self, actor: &str, address: &HashId, event_id: i64) -> Result<()> {
        self.update_delivery(actor, address, "delivery_skipped", |tx| {
            let blocked: (Option<i64>, Option<String>, Option<String>) = tx.query_row(
                "SELECT blocked_event_id, blocked_source_kind, blocked_source_id
                 FROM address_delivery WHERE address_id = ?1",
                params![address.as_str()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?;
            if blocked.0 != Some(event_id) {
                return Err(Error::Conflict("event is not the current delivery block"));
            }
            if blocked.1.as_deref() == Some("chat") {
                let source = blocked
                    .2
                    .ok_or(Error::Conflict("blocked source is incomplete"))?;
                tx.execute(
                    "UPDATE chat_memberships
                     SET cursor_event_id = MAX(cursor_event_id, ?3)
                     WHERE chat_id = ?1 AND address_id = ?2",
                    params![source, address.as_str(), event_id],
                )?;
            } else {
                tx.execute(
                    "UPDATE address_delivery SET cursor_event_id = MAX(cursor_event_id, ?2)
                     WHERE address_id = ?1",
                    params![address.as_str(), event_id],
                )?;
            }
            tx.execute(
                "UPDATE address_delivery SET blocked_event_id = NULL, blocked_error = NULL,
                 blocked_source_kind = NULL, blocked_source_id = NULL, retry_attempt = 0,
                 retry_at = NULL WHERE address_id = ?1",
                params![address.as_str()],
            )?;
            Ok(json!({"event_id":event_id}))
        })
    }

    fn update_delivery(
        &mut self,
        actor: &str,
        address: &HashId,
        kind: &str,
        mutate: impl FnOnce(&Transaction<'_>) -> Result<Value>,
    ) -> Result<()> {
        let at = now_ns();
        let tx = self.write_tx()?;
        ensure_active_address(&tx, address)?;
        let data = mutate(&tx)?;
        append_log(
            &tx,
            "agent_address",
            address.as_str(),
            at,
            actor,
            kind,
            None,
            &data,
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn resolve_object(&self, reference: &ObjectReference) -> Result<ResolvedReference> {
        resolve_object_on(&self.conn, reference)
    }

    fn mail_participants(&self, mail: &HashId) -> Result<Vec<HashId>> {
        let mut stmt = self.conn.prepare(
            "SELECT address_id FROM mail_participants WHERE mail_id = ?1 ORDER BY ordinal",
        )?;
        let rows = stmt.query_map(params![mail.as_str()], |r| r.get::<_, String>(0))?;
        Ok(rows
            .collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter()
            .map(HashId::from_stored)
            .collect())
    }

    fn mail_entries(&self, mail: &HashId) -> Result<Vec<MailEntry>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, event_id, mail_id, from_address, at, actor, content
             FROM mail_entries WHERE mail_id = ?1 ORDER BY event_id",
        )?;
        let rows = stmt.query_map(params![mail.as_str()], entry_tuple)?;
        let tuples = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        tuples
            .into_iter()
            .map(|tuple| self.hydrate_entry(tuple))
            .collect()
    }

    fn hydrate_entry(&self, tuple: EntryTuple) -> Result<MailEntry> {
        let raw = self.raw_references(&HashId::from_stored(&tuple.0))?;
        let references = raw
            .iter()
            .map(|reference| self.resolve_object(reference))
            .collect::<Result<Vec<_>>>()?;
        Ok(MailEntry {
            id: HashId::from_stored(tuple.0),
            event_id: tuple.1,
            mail: HashId::from_stored(tuple.2),
            from: HashId::from_stored(tuple.3),
            at: tuple.4,
            actor: tuple.5,
            content: serde_json::from_str(&tuple.6)?,
            references,
        })
    }

    fn raw_references(&self, entry: &HashId) -> Result<Vec<ObjectReference>> {
        let mut stmt = self.conn.prepare(
            "SELECT target_kind, target_id FROM object_references
             WHERE source_kind = 'mail' AND source_entry_id = ?1 ORDER BY ordinal",
        )?;
        let rows = stmt.query_map(params![entry.as_str()], |r| {
            Ok(ObjectReference {
                kind: r.get(0)?,
                id: HashId::from_stored(r.get::<_, String>(1)?),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    fn read_mail_feed(
        &self,
        predicate: &str,
        address: &str,
        since: i64,
        limit: Option<i64>,
    ) -> Result<Vec<MailFeedEntry>> {
        let sql = format!(
            "SELECT e.id, e.event_id, e.mail_id, e.from_address, e.at, e.actor, e.content, m.name
             FROM mail_entries e JOIN mails m ON m.id = e.mail_id {predicate}
             ORDER BY e.event_id LIMIT ?3"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(
            params![address, since, limit.unwrap_or(i64::MAX).max(0)],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, String>(7)?,
                ))
            },
        )?;
        let tuples = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        let mut out = Vec::new();
        for (id, event_id, mail, from, at, actor, content, mail_name) in tuples {
            let entry =
                self.hydrate_entry((id, event_id, mail.clone(), from, at, actor, content))?;
            out.push(MailFeedEntry {
                mail: HashId::from_stored(mail),
                mail_name,
                entry,
            });
        }
        Ok(out)
    }
}

fn serialize_advances(advances: &BTreeMap<CursorOwner, i64>) -> Value {
    Value::Array(
        advances
            .iter()
            .map(|(owner, event_id)| match owner {
                CursorOwner::AddressMail => {
                    json!({"source_kind":"mail","event_id":event_id})
                }
                CursorOwner::Chat(chat) => {
                    json!({"source_kind":"chat","source_id":chat,"event_id":event_id})
                }
            })
            .collect(),
    )
}

fn apply_serialized_advances(
    tx: &Transaction<'_>,
    address: &HashId,
    advances: &Value,
) -> Result<()> {
    let entries = advances
        .as_array()
        .ok_or(Error::Conflict("stored delivery cursor plan is invalid"))?;
    let mut decoded = BTreeMap::new();
    for entry in entries {
        let kind = entry
            .get("source_kind")
            .and_then(Value::as_str)
            .ok_or(Error::Conflict("stored delivery cursor plan is invalid"))?;
        let event_id = entry
            .get("event_id")
            .and_then(Value::as_i64)
            .ok_or(Error::Conflict("stored delivery cursor plan is invalid"))?;
        let owner = match kind {
            "mail" => CursorOwner::AddressMail,
            "chat" => CursorOwner::Chat(HashId::from_stored(
                entry
                    .get("source_id")
                    .and_then(Value::as_str)
                    .ok_or(Error::Conflict("stored delivery cursor plan is invalid"))?,
            )),
            _ => return Err(Error::Conflict("stored delivery cursor plan is invalid")),
        };
        decoded.insert(owner, event_id);
    }
    apply_cursor_advances(tx, address, &decoded)
}

fn apply_cursor_advances(
    tx: &Transaction<'_>,
    address: &HashId,
    advances: &BTreeMap<CursorOwner, i64>,
) -> Result<()> {
    for (owner, event_id) in advances {
        match owner {
            CursorOwner::AddressMail => {
                tx.execute(
                    "UPDATE address_delivery SET cursor_event_id = MAX(cursor_event_id, ?2)
                     WHERE address_id = ?1",
                    params![address.as_str(), event_id],
                )?;
            }
            CursorOwner::Chat(chat) => {
                tx.execute(
                    "UPDATE chat_memberships
                     SET cursor_event_id = MAX(cursor_event_id, ?3)
                     WHERE chat_id = ?1 AND address_id = ?2",
                    params![chat.as_str(), address.as_str(), event_id],
                )?;
            }
        }
    }
    Ok(())
}

type EntryTuple = (String, i64, String, String, i64, String, String);
type NodeObjectTuple = (
    String,
    String,
    String,
    Option<i64>,
    Option<String>,
    i64,
    i64,
);
type LogObjectTuple = (
    String,
    String,
    i64,
    i64,
    String,
    String,
    Option<String>,
    String,
);
type AddressObjectTuple = (
    String,
    String,
    String,
    String,
    i64,
    Option<i64>,
    Option<String>,
);

fn address_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<AgentAddress> {
    let provider: String = r.get(2)?;
    Ok(AgentAddress {
        id: HashId::from_stored(r.get::<_, String>(0)?),
        name: r.get(1)?,
        provider: provider
            .parse()
            .map_err(|_| rusqlite::Error::InvalidQuery)?,
        session: r.get(3)?,
        cwd: r.get(4)?,
        created_at: r.get(5)?,
        retired_at: r.get(6)?,
        retired_reason: r.get(7)?,
    })
}

fn entry_tuple(r: &rusqlite::Row<'_>) -> rusqlite::Result<EntryTuple> {
    Ok((
        r.get(0)?,
        r.get(1)?,
        r.get(2)?,
        r.get(3)?,
        r.get(4)?,
        r.get(5)?,
        r.get(6)?,
    ))
}

pub(crate) fn serialize_entry_content(content: &Value, max: usize) -> Result<String> {
    let bytes = serde_json::to_vec(content)?;
    if bytes.len() > max {
        return Err(Error::EntryTooLarge {
            actual: bytes.len(),
            max,
        });
    }
    String::from_utf8(bytes).map_err(|_| Error::InvalidInput("mail content is not UTF-8"))
}

pub(crate) fn ensure_active_address(tx: &Transaction<'_>, address: &HashId) -> Result<()> {
    let retired: Option<Option<i64>> = tx
        .query_row(
            "SELECT retired_at FROM agent_addresses WHERE id = ?1",
            params![address.as_str()],
            |r| r.get(0),
        )
        .optional()?;
    match retired {
        None => Err(Error::NotFound("agent address")),
        Some(Some(_)) => Err(Error::RetiredAddress),
        Some(None) => Ok(()),
    }
}

pub(crate) fn validate_references(
    tx: &Transaction<'_>,
    references: &[ObjectReference],
) -> Result<()> {
    for reference in references {
        let resolved = resolve_object_on(tx, reference)?;
        match resolved.state {
            ReferenceState::Live => {}
            ReferenceState::Unsupported => {
                return Err(Error::UnsupportedObjectKind(reference.kind.clone()));
            }
            ReferenceState::Missing | ReferenceState::Tombstoned => {
                return Err(Error::NotFound("referenced object"));
            }
        }
    }
    Ok(())
}

fn insert_mail_entry(
    tx: &Transaction<'_>,
    actor: &str,
    mail: &HashId,
    from: &HashId,
    at: i64,
    content: &str,
    references: &[ObjectReference],
) -> Result<MailEntry> {
    let event_id = next_communication_event_id(tx)?;
    let id = alloc_mail_entry_id(tx, mail.as_str(), from.as_str(), event_id)?;
    tx.execute(
        "INSERT INTO mail_entries(event_id, id, mail_id, from_address, at, actor, content)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            event_id,
            id.as_str(),
            mail.as_str(),
            from.as_str(),
            at,
            actor,
            content
        ],
    )?;
    let mut resolved = Vec::with_capacity(references.len());
    for (ordinal, reference) in references.iter().enumerate() {
        tx.execute(
            "INSERT INTO object_references(source_kind, source_entry_id, ordinal, target_kind, target_id)
             VALUES ('mail', ?1, ?2, ?3, ?4)",
            params![
                id.as_str(),
                ordinal as i64,
                reference.kind,
                reference.id.as_str()
            ],
        )?;
        resolved.push(resolve_object_on(tx, reference)?);
    }
    let topic_addresses = {
        let mut stmt = tx.prepare(
            "SELECT address FROM topic_bindings
             WHERE target_kind = 'bulletin' AND target_id = ?1
               AND tombstoned_at IS NULL ORDER BY address",
        )?;
        stmt.query_map(params![mail.as_str()], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    append_installation_event(
        tx,
        at,
        actor,
        "mail_entry_added",
        "mail",
        mail.as_str(),
        None,
        Some(from.as_str()),
        &topic_addresses,
        &json!({"entry":id,"event_id":event_id,"from":from}),
    )?;
    Ok(MailEntry {
        id,
        event_id,
        mail: mail.clone(),
        from: from.clone(),
        at,
        actor: actor.to_owned(),
        content: serde_json::from_str(content)?,
        references: resolved,
    })
}

pub(crate) fn resolve_object_on(
    conn: &rusqlite::Connection,
    reference: &ObjectReference,
) -> Result<ResolvedReference> {
    let (state, object) = match reference.kind.as_str() {
        "graph" => {
            let row: Option<(String, String, String, i64, i64, i64)> = conn
                .query_row(
                    "SELECT name, description, omega_node_id, sealed, prototype, created_at
                     FROM graphs WHERE id = ?1",
                    params![reference.id.as_str()],
                    |r| {
                        Ok((
                            r.get(0)?,
                            r.get(1)?,
                            r.get(2)?,
                            r.get(3)?,
                            r.get(4)?,
                            r.get(5)?,
                        ))
                    },
                )
                .optional()?;
            live_value(row.map(
                |(name, description, omega, sealed, prototype, created_at)| {
                    json!({"id":reference.id,"name":name,"description":description,"omega":omega,
                    "sealed":sealed != 0,"prototype":prototype != 0,"created_at":created_at})
                },
            ))
        }
        "node" => {
            let row: Option<NodeObjectTuple> = conn
                .query_row(
                    "SELECT name, content, status, lease_expires_at, output, tombstoned, created_at
                     FROM nodes WHERE id = ?1",
                    params![reference.id.as_str()],
                    |r| {
                        Ok((
                            r.get(0)?,
                            r.get(1)?,
                            r.get(2)?,
                            r.get(3)?,
                            r.get(4)?,
                            r.get(5)?,
                            r.get(6)?,
                        ))
                    },
                )
                .optional()?;
            match row {
                None => (ReferenceState::Missing, None),
                Some((_, _, _, _, _, 1, _)) => (ReferenceState::Tombstoned, None),
                Some((name, content, status, lease, output, _, created_at)) => (
                    ReferenceState::Live,
                    Some(json!({"id":reference.id,"name":name,
                        "content":serde_json::from_str::<Value>(&content)?,"status":status,
                        "lease_expires_at":lease,
                        "output":output.map(|v| serde_json::from_str::<Value>(&v)).transpose()?,
                        "created_at":created_at})),
                ),
            }
        }
        "edge" => {
            let row: Option<(String, String, String, i64)> = conn
                .query_row(
                    "SELECT graph_id, from_id, to_id, tombstoned FROM edges WHERE id = ?1",
                    params![reference.id.as_str()],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .optional()?;
            match row {
                None => (ReferenceState::Missing, None),
                Some((_, _, _, 1)) => (ReferenceState::Tombstoned, None),
                Some((graph, from, to, _)) => (
                    ReferenceState::Live,
                    Some(json!({"id":reference.id,"graph":graph,"from":from,"to":to})),
                ),
            }
        }
        "log_entry" => {
            let row: Option<LogObjectTuple> = conn
                .query_row(
                    "SELECT owner_kind, owner_id, seq, at, actor, kind, topic, data
                     FROM log_entries WHERE id = ?1",
                    params![reference.id.as_str()],
                    |r| {
                        Ok((
                            r.get(0)?,
                            r.get(1)?,
                            r.get(2)?,
                            r.get(3)?,
                            r.get(4)?,
                            r.get(5)?,
                            r.get(6)?,
                            r.get(7)?,
                        ))
                    },
                )
                .optional()?;
            live_value(
                row.map(
                    |(owner_kind, owner_id, seq, at, actor, kind, topic, data)| {
                        Ok::<Value, Error>(json!({"id":reference.id,"owner_kind":owner_kind,
                    "owner_id":owner_id,"seq":seq,"at":at,"actor":actor,"kind":kind,
                    "topic":topic,"data":serde_json::from_str::<Value>(&data)?}))
                    },
                )
                .transpose()?,
            )
        }
        "mail" => {
            let row: Option<(String, i64)> = conn
                .query_row(
                    "SELECT name, created_at FROM mails WHERE id = ?1",
                    params![reference.id.as_str()],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let object = if let Some((name, created_at)) = row {
                let mut stmt = conn.prepare(
                    "SELECT address_id FROM mail_participants WHERE mail_id = ?1 ORDER BY ordinal",
                )?;
                let participants = stmt
                    .query_map(params![reference.id.as_str()], |r| r.get::<_, String>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Some(
                    json!({"id":reference.id,"name":name,"participants":participants,
                    "created_at":created_at}),
                )
            } else {
                None
            };
            live_value(object)
        }
        "mail_entry" => {
            let row: Option<EntryTuple> = conn
                .query_row(
                    "SELECT id, event_id, mail_id, from_address, at, actor, content
                     FROM mail_entries WHERE id = ?1",
                    params![reference.id.as_str()],
                    entry_tuple,
                )
                .optional()?;
            let object = if let Some((id, event_id, mail, from, at, actor, content)) = row {
                let mut stmt = conn.prepare(
                    "SELECT target_kind, target_id FROM object_references
                     WHERE source_kind = 'mail' AND source_entry_id = ?1 ORDER BY ordinal",
                )?;
                let references = stmt
                    .query_map(params![id], |r| {
                        Ok(json!({"kind":r.get::<_, String>(0)?,"id":r.get::<_, String>(1)?}))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Some(
                    json!({"id":reference.id,"event_id":event_id,"mail":mail,"from":from,
                    "at":at,"actor":actor,"content":serde_json::from_str::<Value>(&content)?,
                    "references":references}),
                )
            } else {
                None
            };
            live_value(object)
        }
        "chat" => {
            let row: Option<(String, String, i64)> = conn
                .query_row(
                    "SELECT name, creator_address, created_at FROM chats WHERE id = ?1",
                    params![reference.id.as_str()],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            let object = if let Some((name, creator, created_at)) = row {
                let topics = {
                    let mut stmt = conn.prepare(
                        "SELECT address FROM topic_bindings
                         WHERE target_kind = 'chat' AND target_id = ?1
                           AND tombstoned_at IS NULL ORDER BY address",
                    )?;
                    stmt.query_map(params![reference.id.as_str()], |r| r.get::<_, String>(0))?
                        .collect::<rusqlite::Result<Vec<_>>>()?
                };
                let members = {
                    let mut stmt = conn.prepare(
                        "SELECT s.address_id FROM chat_memberships s
                         JOIN agent_addresses a ON a.id = s.address_id
                         WHERE s.chat_id = ?1 AND s.left_at IS NULL
                           AND a.retired_at IS NULL ORDER BY s.joined_at, s.address_id",
                    )?;
                    stmt.query_map(params![reference.id.as_str()], |r| r.get::<_, String>(0))?
                        .collect::<rusqlite::Result<Vec<_>>>()?
                };
                Some(json!({"id":reference.id,"name":name,"creator":creator,
                    "created_at":created_at,"topics":topics,"members":members}))
            } else {
                None
            };
            live_value(object)
        }
        "chat_entry" => {
            let row: Option<EntryTuple> = conn
                .query_row(
                    "SELECT id, event_id, chat_id, from_address, at, actor, content
                     FROM chat_entries WHERE id = ?1",
                    params![reference.id.as_str()],
                    entry_tuple,
                )
                .optional()?;
            let object = if let Some((id, event_id, chat, from, at, actor, content)) = row {
                let mut stmt = conn.prepare(
                    "SELECT target_kind, target_id FROM object_references
                     WHERE source_kind = 'chat' AND source_entry_id = ?1
                     ORDER BY ordinal",
                )?;
                let references = stmt
                    .query_map(params![id], |r| {
                        Ok(json!({"kind":r.get::<_, String>(0)?,"id":r.get::<_, String>(1)?}))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Some(json!({"id":reference.id,"event_id":event_id,
                    "chat":chat,"from":from,"at":at,"actor":actor,
                    "content":serde_json::from_str::<Value>(&content)?,"references":references}))
            } else {
                None
            };
            live_value(object)
        }
        "agent_address" => {
            let row: Option<AddressObjectTuple> = conn
                .query_row(
                    "SELECT name, provider, session_id, cwd, created_at, retired_at, retired_reason
                     FROM agent_addresses WHERE id = ?1",
                    params![reference.id.as_str()],
                    |r| {
                        Ok((
                            r.get(0)?,
                            r.get(1)?,
                            r.get(2)?,
                            r.get(3)?,
                            r.get(4)?,
                            r.get(5)?,
                            r.get(6)?,
                        ))
                    },
                )
                .optional()?;
            live_value(row.map(
                |(name, provider, session, cwd, created_at, retired_at, reason)| {
                    json!({"id":reference.id,"name":name,"provider":provider,"session":session,
                    "cwd":cwd,"created_at":created_at,"retired_at":retired_at,
                    "retired_reason":reason})
                },
            ))
        }
        _ => (ReferenceState::Unsupported, None),
    };
    Ok(ResolvedReference {
        reference: reference.clone(),
        state,
        object,
    })
}

fn live_value(object: Option<Value>) -> (ReferenceState, Option<Value>) {
    if object.is_some() {
        (ReferenceState::Live, object)
    } else {
        (ReferenceState::Missing, None)
    }
}
