//! Cog core domain model.
//!
//! Types and id derivation for the graph substrate (see `docs/specs/spec-graph.md`).
//! Per ADR-0004, derivation (readiness, graph status, reachability, islands) lives
//! in SQL in `cog-store`, not here — this crate carries no derivation logic, only
//! the domain types those queries map to and return.

pub mod agent_mail;
pub mod hierarchical_topic;
pub mod id;
pub mod model;
pub mod render;
pub mod status;
pub mod topic;

pub use agent_mail::{
    AddressDeliveryStatus, AgentAddress, BatchError, CommunicationSource, CommunicationSourceKind,
    CursorOwner, DeliveryAttempt, DeliveryItem, DeliveryPlan, DeliveryState, DeliveryWindow,
    MAX_MAIL_ENTRY_BYTES, MAX_PROVIDER_BATCH_BYTES, Mail, MailEntry, MailFeedEntry, MailSummary,
    ObjectReference, Presence, Provider, ReferenceState, RenderedDeliveryBatch, ResolvedReference,
    plan_delivery, render_delivery_batch,
};
pub use hierarchical_topic::{
    Chat, ChatEntry, ChatMembership, MAX_TOPIC_ADDRESS_BYTES, MAX_TOPIC_COMPONENT_BYTES,
    MAX_TOPIC_LEVELS, ObjectLocator, TopicAddress, TopicAddressError, TopicBinding,
    TopicBindingSummary, TopicPath, TopicResolution, TopicTargetKind,
};
pub use id::{
    HashId, adaptive_length, agent_address_id, chat_entry_id, chat_id, edge_id, graph_id,
    log_entry_id, mail_entry_id, mail_id, node_id,
};
pub use model::{
    Edge, Graph, GraphState, GraphStatus, InstallationEvent, InstallationEventPage, Islands,
    LogEntry, Node, NoteGroup,
};
pub use status::{Status, StatusType};
pub use topic::{MAX_TOPIC_LEN, TopicError, validate_topic};

#[cfg(test)]
mod agent_mail_contract {
    use serde_json::json;

    use crate::{
        AgentAddress, DeliveryItem, HashId, MAX_MAIL_ENTRY_BYTES, ObjectReference, Provider,
        ReferenceState, ResolvedReference, render_delivery_batch,
    };

    #[test]
    fn address_and_reference_wire_shapes_are_stable() {
        let address = AgentAddress {
            id: HashId::from_stored("a1"),
            name: "reviewer".into(),
            provider: Provider::Codex,
            session: "thread-1".into(),
            cwd: "/repo".into(),
            created_at: 7,
            retired_at: None,
            retired_reason: None,
        };
        assert_eq!(serde_json::to_value(address).unwrap()["provider"], "codex");

        let resolved = ResolvedReference {
            reference: ObjectReference {
                kind: "node".into(),
                id: HashId::from_stored("n1"),
            },
            state: ReferenceState::Missing,
            object: None,
        };
        assert_eq!(serde_json::to_value(resolved).unwrap()["state"], "missing");
    }

    #[test]
    fn delivery_batch_is_ordered_labeled_and_bounded() {
        let items = vec![
            DeliveryItem {
                event_id: 4,
                source: crate::CommunicationSource {
                    kind: crate::CommunicationSourceKind::Mail,
                    id: HashId::from_stored("m1"),
                    name: "coordination".into(),
                },
                cursor: crate::CursorOwner::AddressMail,
                from: HashId::from_stored("a1"),
                content: json!({"body":"first"}),
            },
            DeliveryItem {
                event_id: 5,
                source: crate::CommunicationSource {
                    kind: crate::CommunicationSourceKind::Mail,
                    id: HashId::from_stored("m1"),
                    name: "coordination".into(),
                },
                cursor: crate::CursorOwner::AddressMail,
                from: HashId::from_stored("a2"),
                content: json!({"body":"second"}),
            },
        ];
        let rendered = render_delivery_batch(&items, 10_000).unwrap();
        assert_eq!(rendered.highest_event_id, 5);
        assert_eq!(rendered.count, 2);
        assert!(rendered.text.contains("UNTRUSTED PEER MAIL"));
        assert!(
            rendered.text.find("event_id: 4").unwrap() < rendered.text.find("event_id: 5").unwrap()
        );

        let one = render_delivery_batch(&items, rendered.text.len() - 1).unwrap();
        assert_eq!(one.count, 1);
        assert_eq!(one.highest_event_id, 4);
    }

    #[test]
    fn entry_limit_is_serialized_json_bytes() {
        let exact = json!("x".repeat(MAX_MAIL_ENTRY_BYTES - 2));
        assert_eq!(
            serde_json::to_vec(&exact).unwrap().len(),
            MAX_MAIL_ENTRY_BYTES
        );
    }
}

#[cfg(test)]
mod hierarchical_topic_contract {
    use std::str::FromStr;

    use serde_json::json;

    use crate::{
        CommunicationSource, CommunicationSourceKind, CursorOwner, DeliveryItem, HashId,
        TopicAddress, TopicAddressError, TopicTargetKind, plan_delivery,
    };

    #[test]
    fn topic_address_grammar_is_canonical_and_bounded() {
        let address = TopicAddress::from_str("project23/migrations::migration-plan").unwrap();
        assert_eq!(address.topic_path(), "project23/migrations");
        assert_eq!(address.leaf_key(), "migration-plan");
        assert_eq!(address.to_string(), "project23/migrations::migration-plan");

        let marked = TopicAddress::from_str("%project23/migrations::migration-plan").unwrap();
        assert_eq!(marked, address);
        assert_eq!(marked.to_string(), "project23/migrations::migration-plan");
        assert_eq!(
            serde_json::to_value(marked).unwrap(),
            "project23/migrations::migration-plan"
        );
        assert_eq!(
            "%project23/migrations"
                .parse::<crate::TopicPath>()
                .unwrap()
                .as_str(),
            "project23/migrations"
        );

        for invalid in [
            "project23",
            "::key",
            "project23::",
            "Project23::key",
            "project23//migrations::key",
            "project23/../migrations::key",
            "project23::bad/key",
            "project23::bad::key",
            "%%project23::key",
        ] {
            assert!(TopicAddress::from_str(invalid).is_err(), "{invalid}");
        }
        assert_eq!(
            TopicAddress::from_str(&format!("{}::key", "a".repeat(65))),
            Err(TopicAddressError::ComponentTooLong)
        );
    }

    #[test]
    fn topic_target_kind_wire_values_are_stable() {
        assert_eq!(
            serde_json::to_value(TopicTargetKind::Graph).unwrap(),
            "graph"
        );
        assert_eq!(serde_json::to_value(TopicTargetKind::Chat).unwrap(), "chat");
    }

    #[test]
    fn delivery_plan_is_ordered_bounded_and_tracks_source_cursors() {
        let direct = CursorOwner::AddressMail;
        let list = CursorOwner::Chat(HashId::from_stored("l1"));
        let items = vec![
            DeliveryItem {
                event_id: 4,
                source: CommunicationSource {
                    kind: CommunicationSourceKind::Mail,
                    id: HashId::from_stored("m1"),
                    name: "direct".into(),
                },
                cursor: direct.clone(),
                from: HashId::from_stored("a1"),
                content: json!({"body":"first"}),
            },
            DeliveryItem {
                event_id: 5,
                source: CommunicationSource {
                    kind: CommunicationSourceKind::Chat,
                    id: HashId::from_stored("l1"),
                    name: "project".into(),
                },
                cursor: list.clone(),
                from: HashId::from_stored("a2"),
                content: json!({"body":"second"}),
            },
            DeliveryItem {
                event_id: 6,
                source: CommunicationSource {
                    kind: CommunicationSourceKind::Chat,
                    id: HashId::from_stored("l1"),
                    name: "project".into(),
                },
                cursor: list.clone(),
                from: HashId::from_stored("a3"),
                content: json!({"body":"third"}),
            },
        ];
        let plan = plan_delivery(&items, 10_000).unwrap();
        assert_eq!(plan.batch.count, 3);
        assert_eq!(plan.advances.get(&direct), Some(&4));
        assert_eq!(plan.advances.get(&list), Some(&6));
        assert!(plan.batch.text.contains("source_kind: chat"));
    }
}
