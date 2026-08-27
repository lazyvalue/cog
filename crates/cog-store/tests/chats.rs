use std::str::FromStr;

use cog_core::{CursorOwner, ObjectReference, Provider, TopicAddress};
use cog_store::{Error, Store};
use serde_json::json;

fn topic(value: &str) -> TopicAddress {
    TopicAddress::from_str(value).unwrap()
}

fn address(store: &mut Store, name: &str, session: &str) -> cog_core::AgentAddress {
    store
        .register_address("actor", name, Provider::Codex, session, "/repo")
        .unwrap()
}

#[test]
fn creation_is_atomic_requires_an_address_and_auto_joins_creator() {
    let mut store = Store::open_in_memory().unwrap();
    let creator = address(&mut store, "creator", "s1");
    assert!(matches!(
        store.create_chat("actor", "chat", &creator.id, &[]),
        Err(Error::InvalidInput(_))
    ));

    let chat = store
        .create_chat("actor", "chat", &creator.id, &[topic("project23::chat")])
        .unwrap();
    assert_eq!(chat.members, vec![creator.id.clone()]);
    assert_eq!(chat.entries, vec![]);
    assert_eq!(
        store.resolve_chat_locator("project23::chat").unwrap(),
        chat.id
    );
}

#[test]
fn sending_is_member_only_globally_replayable_and_has_shared_order() {
    let mut store = Store::open_in_memory().unwrap();
    let creator = address(&mut store, "creator", "s1");
    let member = address(&mut store, "member", "s2");
    let outsider = address(&mut store, "outsider", "s3");
    let direct = store
        .create_mail(
            "actor",
            "direct",
            &creator.id,
            std::slice::from_ref(&member.id),
            &json!({"n":1}),
            &[],
        )
        .unwrap();
    let chat = store
        .create_chat("actor", "chat", &creator.id, &[topic("project23::chat")])
        .unwrap();
    store.join_chat("actor", &chat.id, &member.id).unwrap();
    assert!(matches!(
        store.send_chat("actor", &chat.id, &outsider.id, &json!({}), &[]),
        Err(Error::Conflict(_))
    ));
    let entry = store
        .send_chat("actor", &chat.id, &creator.id, &json!({"n":2}), &[])
        .unwrap();
    let later = store
        .add_mail_entry("actor", &direct.id, &member.id, &json!({"n":3}), &[])
        .unwrap();
    assert_eq!(entry.event_id, direct.entries[0].event_id + 1);
    assert_eq!(later.event_id, entry.event_id + 1);
    assert_eq!(
        store.chat_entries(&chat.id, Some(0), Some(10)).unwrap()[0].content,
        json!({"n":2})
    );

    let member_pending = store.pending_delivery(&member.id, Some(10)).unwrap();
    assert!(member_pending.iter().any(|item| {
        item.event_id == entry.event_id && item.cursor == CursorOwner::Chat(chat.id.clone())
    }));
    let creator_pending = store.pending_delivery(&creator.id, Some(10)).unwrap();
    assert!(
        creator_pending
            .iter()
            .all(|item| item.event_id != entry.event_id)
    );
}

#[test]
fn leaving_clears_owned_block_and_rejoining_starts_now() {
    let mut store = Store::open_in_memory().unwrap();
    let creator = address(&mut store, "creator", "s1");
    let member = address(&mut store, "member", "s2");
    let chat = store
        .create_chat("actor", "chat", &creator.id, &[topic("project23::chat")])
        .unwrap();
    store.join_chat("actor", &chat.id, &member.id).unwrap();
    let missed = store
        .send_chat("actor", &chat.id, &creator.id, &json!({"n":1}), &[])
        .unwrap();
    store
        .block_delivery_source(
            "broker",
            &member.id,
            missed.event_id,
            &CursorOwner::Chat(chat.id.clone()),
            "rejected",
        )
        .unwrap();
    store.leave_chat("actor", &chat.id, &member.id).unwrap();
    assert!(
        store
            .address_delivery_status(&member.id)
            .unwrap()
            .blocked_event_id
            .is_none()
    );

    let while_away = store
        .send_chat("actor", &chat.id, &creator.id, &json!({"n":2}), &[])
        .unwrap();
    store.join_chat("actor", &chat.id, &member.id).unwrap();
    assert!(
        store
            .pending_delivery(&member.id, Some(10))
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        store
            .chat_entries(&chat.id, Some(missed.event_id), Some(10))
            .unwrap()[0]
            .event_id,
        while_away.event_id
    );
}

#[test]
fn skipping_a_chat_owned_block_advances_only_that_membership() {
    let mut store = Store::open_in_memory().unwrap();
    let creator = address(&mut store, "creator", "s1");
    let member = address(&mut store, "member", "s2");
    let chat = store
        .create_chat("actor", "chat", &creator.id, &[topic("project23::chat")])
        .unwrap();
    store.join_chat("actor", &chat.id, &member.id).unwrap();
    let blocked = store
        .send_chat("actor", &chat.id, &creator.id, &json!({"n":1}), &[])
        .unwrap();
    store
        .block_delivery_source(
            "broker",
            &member.id,
            blocked.event_id,
            &CursorOwner::Chat(chat.id.clone()),
            "rejected",
        )
        .unwrap();

    store
        .skip_delivery("operator", &member.id, blocked.event_id)
        .unwrap();

    assert_eq!(
        store.address_delivery_status(&member.id).unwrap().cursor,
        0,
        "a Chat skip must not move the direct-Mail cursor"
    );
    assert!(store.pending_delivery(&member.id, None).unwrap().is_empty());
    let later = store
        .send_chat("actor", &chat.id, &creator.id, &json!({"n":2}), &[])
        .unwrap();
    assert_eq!(
        store.pending_delivery(&member.id, None).unwrap()[0].event_id,
        later.event_id
    );
}

#[test]
fn references_expand_and_retired_members_cannot_send_or_receive() {
    let mut store = Store::open_in_memory().unwrap();
    let creator = address(&mut store, "creator", "s1");
    let member = address(&mut store, "member", "s2");
    let graph = store.create_graph("actor", "plan", "", None).unwrap();
    let chat = store
        .create_chat("actor", "chat", &creator.id, &[topic("project23::chat")])
        .unwrap();
    store.join_chat("actor", &chat.id, &member.id).unwrap();
    let entry = store
        .send_chat(
            "actor",
            &chat.id,
            &creator.id,
            &json!({}),
            &[ObjectReference {
                kind: "graph".into(),
                id: graph.id,
            }],
        )
        .unwrap();
    assert!(entry.references[0].object.is_some());

    store.retire_address("actor", &member.id, "gone").unwrap();
    assert_eq!(
        store.chat_members(&chat.id).unwrap(),
        vec![creator.id.clone()]
    );
    assert!(matches!(
        store.send_chat("actor", &chat.id, &member.id, &json!({}), &[]),
        Err(Error::RetiredAddress)
    ));
    assert!(matches!(
        store.pending_delivery(&member.id, Some(10)),
        Err(Error::RetiredAddress)
    ));
}
