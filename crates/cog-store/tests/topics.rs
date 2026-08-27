use std::str::FromStr;

use cog_core::{Provider, TopicAddress, TopicPath, TopicTargetKind};
use cog_store::{Error, Store};
use serde_json::json;

fn topic(value: &str) -> TopicAddress {
    TopicAddress::from_str(value).unwrap()
}

#[test]
fn immutable_bindings_are_idempotent_multi_alias_and_permanently_tombstoned() {
    let mut store = Store::open_in_memory().unwrap();
    let graph = store.create_graph("actor", "plan", "", None).unwrap();
    let a = topic("project23/migrations::plan");
    let b = topic("all-migrations::project23");

    let first = store
        .bind_topic("actor", &a, TopicTargetKind::Graph, &graph.id)
        .unwrap();
    assert_eq!(
        store
            .bind_topic("other", &a, TopicTargetKind::Graph, &graph.id)
            .unwrap(),
        first
    );
    store
        .bind_topic("actor", &b, TopicTargetKind::Graph, &graph.id)
        .unwrap();

    let other = store.create_graph("actor", "other", "", None).unwrap();
    assert!(matches!(
        store.bind_topic("actor", &a, TopicTargetKind::Graph, &other.id),
        Err(Error::Conflict(_))
    ));

    let removed = store.remove_topic("actor", &a).unwrap();
    assert!(removed.is_tombstoned());
    assert!(store.resolve_topic(&a).unwrap().binding.is_tombstoned());
    assert!(matches!(
        store.bind_topic("actor", &a, TopicTargetKind::Graph, &graph.id),
        Err(Error::Conflict(_))
    ));
}

#[test]
fn recursive_topic_listing_is_filtered_paginated_and_summary_only() {
    let mut store = Store::open_in_memory().unwrap();
    let one = store.create_graph("actor", "one", "", None).unwrap();
    let two = store.create_graph("actor", "two", "", None).unwrap();
    for (address, graph) in [
        ("project23::overview", &one.id),
        ("project23/migrations::first", &two.id),
        ("project24::overview", &two.id),
    ] {
        store
            .bind_topic("actor", &topic(address), TopicTargetKind::Graph, graph)
            .unwrap();
    }
    let prefix = TopicPath::from_str("project23").unwrap();
    let first = store
        .list_topic_bindings(Some(&prefix), Some(TopicTargetKind::Graph), None, Some(1))
        .unwrap();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].name, "two");
    let second = store
        .list_topic_bindings(Some(&prefix), None, Some(&first[0].address), Some(10))
        .unwrap();
    assert_eq!(second.len(), 1);
    assert_eq!(second[0].name, "one");
}

#[test]
fn root_topic_listing_returns_all_bindings_and_honors_filters() {
    let mut store = Store::open_in_memory().unwrap();
    let one = store.create_graph("actor", "one", "", None).unwrap();
    let two = store.create_graph("actor", "two", "", None).unwrap();
    for (address, graph) in [
        ("project23::overview", &one.id),
        ("project23/migrations::first", &two.id),
        ("project24::overview", &two.id),
    ] {
        store
            .bind_topic("actor", &topic(address), TopicTargetKind::Graph, graph)
            .unwrap();
    }

    let all = store
        .list_topic_bindings(None, None, None, Some(100))
        .unwrap();
    assert_eq!(
        all.iter()
            .map(|binding| binding.address.as_str())
            .collect::<Vec<_>>(),
        vec![
            "project23/migrations::first",
            "project23::overview",
            "project24::overview",
        ]
    );
    assert_eq!(
        store
            .list_topic_bindings(None, None, Some(&all[0].address), Some(1))
            .unwrap()[0]
            .address
            .as_str(),
        "project23::overview"
    );
    assert_eq!(
        store
            .list_topic_bindings(None, Some(TopicTargetKind::Graph), None, Some(100))
            .unwrap()
            .len(),
        3
    );
    assert!(
        store
            .list_topic_bindings(None, Some(TopicTargetKind::Chat), None, Some(100))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn atomic_graph_creation_topics_and_transparent_locators() {
    let mut store = Store::open_in_memory().unwrap();
    let occupied = store.create_graph("actor", "occupied", "", None).unwrap();
    let taken = topic("project23::taken");
    store
        .bind_topic("actor", &taken, TopicTargetKind::Graph, &occupied.id)
        .unwrap();

    let result =
        store.create_graph_with_topics("actor", "new", "", None, &[topic("project23::new"), taken]);
    assert!(matches!(result, Err(Error::Conflict(_))));
    assert!(store.list_graphs().unwrap().iter().all(|g| g.name != "new"));

    let created = store
        .create_graph_with_topics(
            "actor",
            "resolved",
            "",
            Some(&json!({})),
            &[topic("project23::resolved")],
        )
        .unwrap();
    assert_eq!(
        store.resolve_graph_locator("project23::resolved").unwrap(),
        created.id
    );
}

#[test]
fn bulletin_bindings_reject_addressed_mail_and_resolve_complete_history() {
    let mut store = Store::open_in_memory().unwrap();
    let sender = store
        .register_address("actor", "sender", Provider::Codex, "s1", "/repo")
        .unwrap();
    let recipient = store
        .register_address("actor", "recipient", Provider::Claude, "s2", "/repo")
        .unwrap();
    let bulletin = store
        .create_mail("actor", "bulletin", &sender.id, &[], &json!({"n":1}), &[])
        .unwrap();
    store
        .add_mail_entry("actor", &bulletin.id, &sender.id, &json!({"n":2}), &[])
        .unwrap();
    let address = topic("project23::bulletin");
    store
        .bind_topic("actor", &address, TopicTargetKind::Bulletin, &bulletin.id)
        .unwrap();
    assert_eq!(
        store.resolve_topic(&address).unwrap().object.unwrap()["entries"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    let addressed = store
        .create_mail(
            "actor",
            "direct",
            &sender.id,
            &[recipient.id],
            &json!({}),
            &[],
        )
        .unwrap();
    assert!(matches!(
        store.bind_topic(
            "actor",
            &topic("project23::direct"),
            TopicTargetKind::Bulletin,
            &addressed.id,
        ),
        Err(Error::Conflict(_))
    ));
}
