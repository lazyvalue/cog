//! Durable installation-wide mutation journal reads.

use cog_core::{HashId, InstallationEvent, InstallationEventPage};
use rusqlite::params_from_iter;
use rusqlite::types::Value as SqlValue;

use crate::{Result, Store};

/// Composable forward-only filters for installation event recall and follow.
#[derive(Debug, Clone, Default)]
pub struct InstallationEventFilter {
    pub since: Option<i64>,
    pub limit: Option<i64>,
    pub kinds: Vec<String>,
    pub entity_kinds: Vec<String>,
    /// Canonical Topic Address (exact) or Topic path (recursive).
    pub topic: Option<String>,
    pub address: Option<HashId>,
}

impl Store {
    /// Read a bounded page oldest-first. The query is capped at the returned
    /// high-water cursor, so concurrent writers cannot produce events newer
    /// than `cursor` in this page even when using another SQLite connection.
    pub fn installation_events(
        &self,
        filter: &InstallationEventFilter,
    ) -> Result<InstallationEventPage> {
        let cursor = self.installation_event_high_water()?;
        let mut sql = String::from(
            "SELECT event_id, at, actor, kind, entity_kind, entity_id,
                    graph_id, address_id, topic_addresses, data
             FROM installation_events
             WHERE event_id > ? AND event_id <= ?",
        );
        let mut args = vec![
            SqlValue::Integer(filter.since.unwrap_or(0).max(0)),
            SqlValue::Integer(cursor),
        ];
        add_in_filter(&mut sql, &mut args, "kind", &filter.kinds);
        add_in_filter(&mut sql, &mut args, "entity_kind", &filter.entity_kinds);
        if let Some(address) = &filter.address {
            sql.push_str(" AND address_id = ?");
            args.push(SqlValue::Text(address.as_str().to_owned()));
        }
        if let Some(topic) = &filter.topic {
            if topic.contains("::") {
                sql.push_str(
                    " AND EXISTS (
                         SELECT 1 FROM json_each(installation_events.topic_addresses)
                         WHERE value = ?
                     )",
                );
                args.push(SqlValue::Text(topic.clone()));
            } else {
                sql.push_str(
                    " AND EXISTS (
                         SELECT 1 FROM json_each(installation_events.topic_addresses)
                         WHERE value LIKE ? ESCAPE '\\' OR value LIKE ? ESCAPE '\\'
                     )",
                );
                let escaped = escape_like(topic);
                args.push(SqlValue::Text(format!("{escaped}::%")));
                args.push(SqlValue::Text(format!("{escaped}/%")));
            }
        }
        sql.push_str(" ORDER BY event_id LIMIT ?");
        args.push(SqlValue::Integer(
            filter.limit.unwrap_or(100).clamp(0, 1_000),
        ));

        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(args), |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, Option<String>>(7)?,
                row.get::<_, String>(8)?,
                row.get::<_, String>(9)?,
            ))
        })?;
        let mut events = Vec::new();
        for row in rows {
            let (
                event_id,
                at,
                actor,
                kind,
                entity_kind,
                entity_id,
                graph_id,
                address_id,
                topic_addresses,
                data,
            ) = row?;
            events.push(InstallationEvent {
                event_id,
                at,
                actor,
                kind,
                entity_kind,
                entity_id,
                graph_id: graph_id.map(HashId::from_stored),
                address_id: address_id.map(HashId::from_stored),
                topic_addresses: serde_json::from_str(&topic_addresses)?,
                data: serde_json::from_str(&data)?,
            });
        }
        Ok(InstallationEventPage { cursor, events })
    }

    pub fn installation_event_high_water(&self) -> Result<i64> {
        Ok(self.conn.query_row(
            "SELECT COALESCE(MAX(event_id), 0) FROM installation_events",
            [],
            |row| row.get(0),
        )?)
    }
}

fn add_in_filter(sql: &mut String, args: &mut Vec<SqlValue>, column: &str, values: &[String]) {
    if values.is_empty() {
        return;
    }
    // `column` is always one of the fixed internal literals supplied above.
    sql.push_str(&format!(" AND {column} IN ("));
    for (index, value) in values.iter().enumerate() {
        if index > 0 {
            sql.push(',');
        }
        sql.push('?');
        args.push(SqlValue::Text(value.clone()));
    }
    sql.push(')');
}

fn escape_like(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

#[cfg(test)]
mod tests {
    use super::*;
    use cog_core::{Provider, TopicAddress};

    #[test]
    fn journal_is_global_filtered_and_topic_aware() {
        let mut store = Store::open_in_memory().unwrap();
        let address = store
            .register_address("actor", "agent", Provider::Codex, "session", "/tmp")
            .unwrap();
        let topic: TopicAddress = "project23/migrations::plan".parse().unwrap();
        let graph = store
            .create_graph_with_topics("actor", "graph", "", None, &[topic])
            .unwrap();
        store
            .add_graph_note(
                "actor",
                &graph.id,
                "decision",
                &serde_json::json!({"ok":true}),
            )
            .unwrap();

        let page = store
            .installation_events(&InstallationEventFilter {
                topic: Some("project23".to_owned()),
                ..Default::default()
            })
            .unwrap();
        assert!(page.cursor >= 4);
        assert!(page.events.iter().any(|event| event.kind == "topic_bound"));
        assert!(page.events.iter().any(|event| event.kind == "note"));
        assert!(page.events.iter().all(|event| {
            event
                .topic_addresses
                .iter()
                .any(|topic| topic == "project23/migrations::plan")
        }));

        let agent_page = store
            .installation_events(&InstallationEventFilter {
                address: Some(address.id),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(agent_page.events[0].kind, "address_registered");
        assert!(
            store
                .installation_events(&InstallationEventFilter {
                    since: Some(page.cursor),
                    ..Default::default()
                })
                .unwrap()
                .events
                .is_empty()
        );
    }
}
