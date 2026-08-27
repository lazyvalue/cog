use cog_core::{
    DeliveryState, HashId, MAX_MAIL_ENTRY_BYTES, ObjectReference, Presence, Provider,
    ReferenceState, TopicAddress, plan_delivery,
};
use cog_store::{Error, Store};
use serde_json::json;
use std::str::FromStr;

#[test]
fn addressed_mail_is_atomic_append_only_and_resolved() {
    let mut store = Store::open_in_memory().unwrap();
    let alice = store
        .register_address("operator", "alice", Provider::Codex, "thread-a", "/repo")
        .unwrap();
    let bob = store
        .register_address("operator", "bob", Provider::Claude, "session-b", "/repo")
        .unwrap();
    let graph = store.create_graph("operator", "work", "", None).unwrap();

    let mail = store
        .create_mail(
            "operator",
            "coordination",
            &alice.id,
            std::slice::from_ref(&bob.id),
            &json!({"body":"start"}),
            &[ObjectReference {
                kind: "graph".into(),
                id: graph.id.clone(),
            }],
        )
        .unwrap();
    assert_eq!(mail.participants, vec![alice.id.clone(), bob.id.clone()]);
    assert_eq!(mail.entries.len(), 1);
    assert_eq!(mail.entries[0].references[0].state, ReferenceState::Live);

    let reply = store
        .add_mail_entry("bob-actor", &mail.id, &bob.id, &json!({"body":"ack"}), &[])
        .unwrap();
    assert!(reply.event_id > mail.entries[0].event_id);
    assert_eq!(store.get_mail(&mail.id).unwrap().unwrap().entries.len(), 2);

    let alice_feed = store.mail_inbox(&alice.id, None, None).unwrap();
    assert_eq!(alice_feed.len(), 1);
    assert_eq!(alice_feed[0].entry.id, reply.id);

    let unknown = HashId::from_stored("missing");
    assert!(matches!(
        store.create_mail("operator", "bad", &alice.id, &[unknown], &json!({}), &[]),
        Err(Error::NotFound("agent address"))
    ));
    assert_eq!(store.list_mails().unwrap().len(), 1);
}

#[test]
fn bulletins_are_fetch_only_and_retirement_is_terminal() {
    let mut store = Store::open_in_memory().unwrap();
    let alice = store
        .register_address("operator", "same name", Provider::Codex, "a", "/repo")
        .unwrap();
    let _same_name = store
        .register_address("operator", "same name", Provider::Claude, "b", "/repo")
        .unwrap();
    let bulletin = store
        .create_mail(
            "operator",
            "notice",
            &alice.id,
            &[],
            &json!({"notice":true}),
            &[],
        )
        .unwrap();
    assert_eq!(store.mail_bulletins(None, None).unwrap().len(), 1);
    assert!(store.mail_inbox(&alice.id, None, None).unwrap().is_empty());

    store
        .retire_address("operator", &alice.id, "session deleted")
        .unwrap();
    assert!(matches!(
        store.add_mail_entry("operator", &bulletin.id, &alice.id, &json!({}), &[]),
        Err(Error::RetiredAddress)
    ));
    assert_eq!(store.mail_bulletins(None, None).unwrap().len(), 1);
}

#[test]
fn presence_and_delivery_transitions_are_durable() {
    let mut store = Store::open_in_memory().unwrap();
    let address = store
        .register_address("operator", "worker", Provider::Codex, "t", "/repo")
        .unwrap();
    store
        .acquire_presence("broker", &address.id, "instance-1", i64::MAX)
        .unwrap();
    let status = store.address_delivery_status(&address.id).unwrap();
    assert_eq!(status.presence, Presence::Online);
    assert_eq!(status.state, DeliveryState::Ready);

    store
        .block_delivery("broker", &address.id, 9, "rejected")
        .unwrap();
    assert_eq!(
        store.address_delivery_status(&address.id).unwrap().state,
        DeliveryState::Blocked
    );
    store.retry_delivery("operator", &address.id).unwrap();
    store.advance_delivery("broker", &address.id, 9).unwrap();
    assert_eq!(
        store.address_delivery_status(&address.id).unwrap().cursor,
        9
    );
}

#[test]
fn references_preserve_tombstones_and_return_current_objects() {
    let mut store = Store::open_in_memory().unwrap();
    let address = store
        .register_address("operator", "author", Provider::Codex, "t", "/repo")
        .unwrap();
    let graph = store.create_graph("operator", "work", "", None).unwrap();
    let node = store
        .add_node("operator", &graph.id, "target", &json!({"v":1}))
        .unwrap();
    let mail = store
        .create_mail(
            "operator",
            "refs",
            &address.id,
            &[],
            &json!({}),
            &[ObjectReference {
                kind: "node".into(),
                id: node.id.clone(),
            }],
        )
        .unwrap();
    assert_eq!(
        mail.entries[0].references[0].object.as_ref().unwrap()["name"],
        "target"
    );
    store.tombstone_node("operator", &node.id).unwrap();
    let reread = store.get_mail(&mail.id).unwrap().unwrap();
    assert_eq!(
        reread.entries[0].references[0].state,
        ReferenceState::Tombstoned
    );
    assert_eq!(reread.entries[0].references[0].reference.id, node.id);
}

#[test]
fn entry_size_and_unsupported_reference_reject_the_whole_write() {
    let mut store = Store::open_in_memory().unwrap();
    let address = store
        .register_address("operator", "author", Provider::Codex, "t", "/repo")
        .unwrap();
    let too_large = json!("x".repeat(MAX_MAIL_ENTRY_BYTES));
    assert!(matches!(
        store.create_mail("operator", "large", &address.id, &[], &too_large, &[]),
        Err(Error::EntryTooLarge { .. })
    ));
    assert!(matches!(
        store.create_mail(
            "operator",
            "bad ref",
            &address.id,
            &[],
            &json!({}),
            &[ObjectReference {
                kind: "future_kind".into(),
                id: HashId::from_stored("x")
            }]
        ),
        Err(Error::UnsupportedObjectKind(_))
    ));
    assert!(store.list_mails().unwrap().is_empty());
}

#[test]
fn edges_and_logs_have_referenceable_stable_ids() {
    let mut store = Store::open_in_memory().unwrap();
    let graph = store.create_graph("operator", "work", "", None).unwrap();
    let node = store
        .add_node("operator", &graph.id, "n", &json!({}))
        .unwrap();
    store
        .add_edge("operator", &graph.id, &node.id, &graph.omega)
        .unwrap();
    let edge = store.list_edges(&graph.id).unwrap().remove(0);
    let log = store.graph_log(&graph.id).unwrap().remove(0);
    assert_eq!(
        store
            .resolve_object(&ObjectReference {
                kind: "edge".into(),
                id: edge.id
            })
            .unwrap()
            .state,
        ReferenceState::Live
    );
    assert_eq!(
        store
            .resolve_object(&ObjectReference {
                kind: "log_entry".into(),
                id: log.id
            })
            .unwrap()
            .state,
        ReferenceState::Live
    );
}

#[test]
fn delivery_attempts_coalesce_mixed_sources_and_advance_only_on_completion() {
    let mut store = Store::open_in_memory().unwrap();
    let sender = store
        .register_address("operator", "sender", Provider::Codex, "sender", "/repo")
        .unwrap();
    let recipient = store
        .register_address(
            "operator",
            "recipient",
            Provider::Claude,
            "recipient",
            "/repo",
        )
        .unwrap();
    let direct = store
        .create_mail(
            "operator",
            "direct",
            &sender.id,
            std::slice::from_ref(&recipient.id),
            &json!({"source":"mail"}),
            &[],
        )
        .unwrap();
    let chat = store
        .create_chat(
            "operator",
            "shared",
            &sender.id,
            &[TopicAddress::from_str("delivery::shared").unwrap()],
        )
        .unwrap();
    store
        .join_chat("operator", &chat.id, &recipient.id)
        .unwrap();
    let chat_entry = store
        .send_chat(
            "operator",
            &chat.id,
            &sender.id,
            &json!({"source":"chat"}),
            &[],
        )
        .unwrap();

    let first = direct.entries[0].event_id;
    let highest = chat_entry.event_id;
    let started = store
        .observe_delivery_window("broker", &recipient.id, first, 100, 30, 60)
        .unwrap();
    assert_eq!(started.pending_since, 100);
    assert_eq!(started.deliver_after, 130);
    let unchanged = store
        .observe_delivery_window("broker", &recipient.id, first, 120, 30, 60)
        .unwrap();
    assert_eq!(unchanged.deliver_after, 130);
    let extended = store
        .observe_delivery_window("broker", &recipient.id, highest, 125, 30, 60)
        .unwrap();
    assert_eq!(extended.deliver_after, 155);

    let pending = store.pending_delivery(&recipient.id, None).unwrap();
    let plan = plan_delivery(&pending, usize::MAX).unwrap();
    let attempt = store
        .begin_delivery_attempt("broker", &recipient.id, &plan)
        .unwrap();
    let in_flight = store.address_delivery_status(&recipient.id).unwrap();
    assert_eq!(in_flight.state, DeliveryState::InFlight);
    assert_eq!(in_flight.cursor, 0);
    assert_eq!(in_flight.attempt.unwrap().id, attempt.id);
    assert_eq!(
        store.pending_delivery(&recipient.id, None).unwrap().len(),
        2
    );

    store
        .complete_delivery_attempt("broker", &recipient.id, attempt.id)
        .unwrap();
    let completed = store.address_delivery_status(&recipient.id).unwrap();
    assert_eq!(completed.state, DeliveryState::Ready);
    assert_eq!(completed.cursor, first);
    assert!(completed.window.is_none());
    assert!(completed.attempt.is_none());
    assert!(
        store
            .pending_delivery(&recipient.id, None)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn failed_and_recovered_attempts_leave_pending_delivery_untouched() {
    let mut store = Store::open_in_memory().unwrap();
    let sender = store
        .register_address("operator", "sender", Provider::Codex, "sender", "/repo")
        .unwrap();
    let recipient = store
        .register_address(
            "operator",
            "recipient",
            Provider::Codex,
            "recipient",
            "/repo",
        )
        .unwrap();
    store
        .create_mail(
            "operator",
            "direct",
            &sender.id,
            std::slice::from_ref(&recipient.id),
            &json!({"body":"wake"}),
            &[],
        )
        .unwrap();
    let pending = store.pending_delivery(&recipient.id, None).unwrap();
    let plan = plan_delivery(&pending, usize::MAX).unwrap();
    store
        .observe_delivery_window(
            "broker",
            &recipient.id,
            plan.batch.highest_event_id,
            100,
            30,
            60,
        )
        .unwrap();

    let failed = store
        .begin_delivery_attempt("broker", &recipient.id, &plan)
        .unwrap();
    store
        .fail_delivery_attempt("broker", &recipient.id, failed.id, "provider failed")
        .unwrap();
    assert_eq!(
        store.address_delivery_status(&recipient.id).unwrap().state,
        DeliveryState::Coalescing
    );
    assert_eq!(
        store.pending_delivery(&recipient.id, None).unwrap().len(),
        1
    );

    let abandoned = store
        .begin_delivery_attempt("broker", &recipient.id, &plan)
        .unwrap();
    assert_eq!(
        store.recover_inflight_delivery_attempts("broker").unwrap(),
        1
    );
    assert_eq!(
        store.pending_delivery(&recipient.id, None).unwrap().len(),
        1
    );
    assert!(
        store
            .complete_delivery_attempt("broker", &recipient.id, abandoned.id)
            .is_err()
    );
}

#[test]
fn idle_addresses_are_not_retired_without_a_recorded_provider_failure() {
    let mut store = Store::open_in_memory().unwrap();
    let address = store
        .register_address("operator", "idle", Provider::Codex, "idle", "/repo")
        .unwrap();
    assert!(
        store
            .retire_offline_before("broker", i64::MAX)
            .unwrap()
            .is_empty()
    );
    assert!(
        !store
            .get_address(&address.id)
            .unwrap()
            .unwrap()
            .is_retired()
    );

    store
        .schedule_delivery_retry("broker", &address.id, i64::MAX, "offline")
        .unwrap();
    assert_eq!(
        store.retire_offline_before("broker", i64::MAX).unwrap(),
        vec![address.id]
    );
}
