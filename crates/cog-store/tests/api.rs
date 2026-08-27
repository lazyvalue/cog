//! Contract tests for the cog-store public API — the seam other crates depend on.

use std::collections::BTreeSet;

use cog_core::{GraphStatus, Islands, Status, TopicError};
use cog_store::{Error, LogFilter, Store};
use serde_json::json;

const ACTOR: &str = "tester";

fn store() -> Store {
    Store::open_in_memory().unwrap()
}

#[test]
fn new_graph_has_omega_and_is_open() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "g", "desc", None).unwrap();

    let fetched = s.get_graph(&g.id).unwrap().unwrap();
    assert_eq!(fetched.name, "g");
    assert!(!fetched.sealed);

    // Omega exists and, with no predecessors, is the sole ready node.
    assert!(s.get_node(&g.omega).unwrap().is_some());
    assert_eq!(s.ready_set(&g.id).unwrap(), vec![g.omega.clone()]);

    let state = s.graph_state(&g.id).unwrap().unwrap();
    assert_eq!(state.status, GraphStatus::Open);
    assert_eq!(state.islands, Islands::None);
    assert!(!state.sealed);
}

#[test]
fn new_graph_is_not_a_prototype() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "g", "desc", None).unwrap();
    assert!(!g.prototype);
    assert!(!s.get_graph(&g.id).unwrap().unwrap().prototype);
}

#[test]
fn readiness_flows_along_a_chain_to_completion() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "g", "", None).unwrap();
    let a = s.add_node(ACTOR, &g.id, "n", &json!({"t": "a"})).unwrap();
    s.add_edge(ACTOR, &g.id, &a.id, &g.omega).unwrap();

    // a is a root and ready; omega waits on a.
    assert_eq!(s.ready_set(&g.id).unwrap(), vec![a.id.clone()]);
    assert!(!s.is_ready(&g.omega).unwrap());

    s.claim(ACTOR, &a.id).unwrap();
    s.close(ACTOR, &a.id, Status::Done, None).unwrap();

    // omega now unblocked.
    assert_eq!(s.ready_set(&g.id).unwrap(), vec![g.omega.clone()]);

    s.claim(ACTOR, &g.omega).unwrap();
    s.close(ACTOR, &g.omega, Status::Done, None).unwrap();
    assert_eq!(
        s.graph_state(&g.id).unwrap().unwrap().status,
        GraphStatus::Complete
    );
}

#[test]
fn double_claim_loses() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "g", "", None).unwrap();
    let a = s.add_node(ACTOR, &g.id, "n", &json!({})).unwrap();

    s.claim(ACTOR, &a.id).unwrap();
    match s.claim(ACTOR, &a.id) {
        Err(Error::Conflict(_)) => {}
        other => panic!("second claim must conflict, got {other:?}"),
    }
}

#[test]
fn failure_unblocks_successors_like_done() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "g", "", None).unwrap();
    let a = s.add_node(ACTOR, &g.id, "n", &json!({})).unwrap();
    s.add_edge(ACTOR, &g.id, &a.id, &g.omega).unwrap();

    s.close(ACTOR, &a.id, Status::Failed, None).unwrap();
    assert!(
        s.is_ready(&g.omega).unwrap(),
        "a failed predecessor still unblocks its successor"
    );
}

#[test]
fn reopen_regresses_downstream_readiness() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "g", "", None).unwrap();
    let a = s.add_node(ACTOR, &g.id, "n", &json!({})).unwrap();
    s.add_edge(ACTOR, &g.id, &a.id, &g.omega).unwrap();

    s.close(ACTOR, &a.id, Status::Done, None).unwrap();
    assert!(s.is_ready(&g.omega).unwrap());

    s.reopen(ACTOR, &a.id).unwrap();
    assert!(
        !s.is_ready(&g.omega).unwrap(),
        "reopening a predecessor must un-ready its successor"
    );
}

#[test]
fn cycles_are_rejected() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "g", "", None).unwrap();
    let a = s.add_node(ACTOR, &g.id, "n", &json!({"n": "a"})).unwrap();
    let b = s.add_node(ACTOR, &g.id, "n", &json!({"n": "b"})).unwrap();

    s.add_edge(ACTOR, &g.id, &a.id, &b.id).unwrap();
    assert!(matches!(
        s.add_edge(ACTOR, &g.id, &b.id, &a.id),
        Err(Error::Cycle)
    ));
    assert!(matches!(
        s.add_edge(ACTOR, &g.id, &a.id, &a.id),
        Err(Error::Cycle)
    ));
}

#[test]
fn omega_has_no_outgoing_edges() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "g", "", None).unwrap();
    let a = s.add_node(ACTOR, &g.id, "n", &json!({})).unwrap();
    assert!(matches!(
        s.add_edge(ACTOR, &g.id, &g.omega, &a.id),
        Err(Error::Conflict(_))
    ));
}

#[test]
fn islands_are_separate_from_the_primary_axis() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "g", "", None).unwrap();
    // An island: a node with no path to omega.
    let orphan = s
        .add_node(ACTOR, &g.id, "n", &json!({"n": "orphan"}))
        .unwrap();

    assert_eq!(s.islands(&g.id).unwrap(), vec![orphan.id.clone()]);
    assert!(!s.is_ready(&orphan.id).unwrap(), "islands are never ready");
    assert!(!s.ready_set(&g.id).unwrap().contains(&orphan.id));

    let state = s.graph_state(&g.id).unwrap().unwrap();
    assert_eq!(state.islands, Islands::Incomplete);
    // Omega is still ready, so the primary axis is unaffected.
    assert_eq!(state.status, GraphStatus::Open);
}

#[test]
fn claimed_node_cannot_be_removed() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "g", "", None).unwrap();
    let a = s.add_node(ACTOR, &g.id, "n", &json!({})).unwrap();

    s.claim(ACTOR, &a.id).unwrap();
    assert!(matches!(
        s.tombstone_node(ACTOR, &a.id),
        Err(Error::ClaimedRemoval)
    ));

    s.release(ACTOR, &a.id).unwrap();
    s.tombstone_node(ACTOR, &a.id).unwrap();
    // Tombstoned node drops out of the ready set.
    assert!(!s.ready_set(&g.id).unwrap().contains(&a.id));
}

#[test]
fn sealing_blocks_mutation_but_allows_unseal() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "g", "", None).unwrap();

    s.seal(ACTOR, &g.id).unwrap();
    assert!(matches!(
        s.add_node(ACTOR, &g.id, "n", &json!({})),
        Err(Error::Sealed)
    ));
    assert!(s.graph_state(&g.id).unwrap().unwrap().sealed);

    s.unseal(ACTOR, &g.id).unwrap();
    s.add_node(ACTOR, &g.id, "n", &json!({})).unwrap();
}

#[test]
fn mark_and_unmark_toggle_the_prototype_flag() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "g", "", None).unwrap();

    s.mark_prototype(ACTOR, &g.id).unwrap();
    assert!(s.get_graph(&g.id).unwrap().unwrap().prototype);

    s.unmark_prototype(ACTOR, &g.id).unwrap();
    assert!(!s.get_graph(&g.id).unwrap().unwrap().prototype);
}

#[test]
fn marking_prototype_is_exempt_from_the_sealed_guard() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "g", "", None).unwrap();

    s.seal(ACTOR, &g.id).unwrap();
    // Marking a sealed graph as a prototype succeeds (spec-prototypes).
    s.mark_prototype(ACTOR, &g.id).unwrap();

    let got = s.get_graph(&g.id).unwrap().unwrap();
    assert!(got.sealed);
    assert!(got.prototype);
}

#[test]
fn clone_copies_non_omega_nodes_and_internal_edges() {
    let mut s = store();
    // Source prototype: a → b, plus omega (never copied).
    let src = s.create_graph(ACTOR, "proto", "", None).unwrap();
    let a = s.add_node(ACTOR, &src.id, "n", &json!({"n": "a"})).unwrap();
    let b = s.add_node(ACTOR, &src.id, "n", &json!({"n": "b"})).unwrap();
    s.add_edge(ACTOR, &src.id, &a.id, &b.id).unwrap();
    s.add_edge(ACTOR, &src.id, &b.id, &src.omega).unwrap();
    s.mark_prototype(ACTOR, &src.id).unwrap();

    let tgt = s.create_graph(ACTOR, "tgt", "", None).unwrap();
    let mapping = s.clone(ACTOR, &src.id, &tgt.id).unwrap();

    // Two non-omega nodes copied; the source omega is not in the mapping.
    assert_eq!(mapping.len(), 2);
    let sources: Vec<_> = mapping.iter().map(|(sid, _)| sid.clone()).collect();
    assert!(sources.contains(&a.id) && sources.contains(&b.id));
    assert!(!sources.contains(&src.omega));

    // The new nodes are fresh ids, live in the target, and open.
    for (sid, nid) in &mapping {
        assert_ne!(sid, nid, "cloned node gets a fresh id");
        let n = s.get_node(nid).unwrap().unwrap();
        assert_eq!(n.status, Status::Open);
    }
    let target_nodes: Vec<_> = s
        .list_nodes(&tgt.id, false)
        .unwrap()
        .into_iter()
        .map(|n| n.id)
        .collect();
    for (_, nid) in &mapping {
        assert!(target_nodes.contains(nid));
    }

    // The one internal edge (a→b) is copied; the b→omega edge is not.
    assert_eq!(s.list_edges(&tgt.id).unwrap().len(), 1);
}

#[test]
fn node_name_round_trips_and_omega_and_clone_carry_it() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "g", "", None).unwrap();

    // A node's name round-trips through get_node.
    let a = s.add_node(ACTOR, &g.id, "step-a", &json!({})).unwrap();
    assert_eq!(a.name, "step-a");
    assert_eq!(s.get_node(&a.id).unwrap().unwrap().name, "step-a");

    // The omega node is named "omega".
    assert_eq!(s.get_node(&g.omega).unwrap().unwrap().name, "omega");

    // A cloned node keeps the source node's name.
    let proto = s.create_graph(ACTOR, "proto", "", None).unwrap();
    let src = s.add_node(ACTOR, &proto.id, "keep-me", &json!({})).unwrap();
    s.add_edge(ACTOR, &proto.id, &src.id, &proto.omega).unwrap();
    s.mark_prototype(ACTOR, &proto.id).unwrap();
    let tgt = s.create_graph(ACTOR, "tgt", "", None).unwrap();
    let mapping = s.clone(ACTOR, &proto.id, &tgt.id).unwrap();
    let (_, cloned) = mapping.into_iter().next().unwrap();
    assert_eq!(s.get_node(&cloned).unwrap().unwrap().name, "keep-me");
}

#[test]
fn cloned_sinks_are_islands_until_wired() {
    let mut s = store();
    let src = s.create_graph(ACTOR, "proto", "", None).unwrap();
    let sink = s
        .add_node(ACTOR, &src.id, "n", &json!({"n": "sink"}))
        .unwrap();
    s.add_edge(ACTOR, &src.id, &sink.id, &src.omega).unwrap();
    s.mark_prototype(ACTOR, &src.id).unwrap();

    let tgt = s.create_graph(ACTOR, "tgt", "", None).unwrap();
    let mapping = s.clone(ACTOR, &src.id, &tgt.id).unwrap();
    let (_, cloned_sink) = mapping.into_iter().next().unwrap();

    // No path to the target omega: the cloned sink is an island and not ready.
    assert!(s.islands(&tgt.id).unwrap().contains(&cloned_sink));
    assert!(!s.is_ready(&cloned_sink).unwrap());

    // Wiring it to the target omega removes it from the islands.
    s.add_edge(ACTOR, &tgt.id, &cloned_sink, &tgt.omega)
        .unwrap();
    assert!(!s.islands(&tgt.id).unwrap().contains(&cloned_sink));
}

#[test]
fn clone_rejects_a_non_prototype_source() {
    let mut s = store();
    let src = s.create_graph(ACTOR, "plain", "", None).unwrap();
    let tgt = s.create_graph(ACTOR, "tgt", "", None).unwrap();
    assert!(matches!(
        s.clone(ACTOR, &src.id, &tgt.id),
        Err(Error::Conflict(_))
    ));
}

#[test]
fn clone_rejects_a_sealed_target() {
    let mut s = store();
    let src = s.create_graph(ACTOR, "proto", "", None).unwrap();
    s.mark_prototype(ACTOR, &src.id).unwrap();
    let tgt = s.create_graph(ACTOR, "tgt", "", None).unwrap();
    s.seal(ACTOR, &tgt.id).unwrap();
    assert!(matches!(
        s.clone(ACTOR, &src.id, &tgt.id),
        Err(Error::Sealed)
    ));
}

#[test]
fn clone_rejects_source_equal_to_target() {
    let mut s = store();
    let src = s.create_graph(ACTOR, "proto", "", None).unwrap();
    s.mark_prototype(ACTOR, &src.id).unwrap();
    assert!(matches!(
        s.clone(ACTOR, &src.id, &src.id),
        Err(Error::Conflict(_))
    ));
}

#[test]
fn clone_of_an_empty_prototype_is_a_no_op_with_one_log_event() {
    let mut s = store();
    // A prototype with only its omega.
    let src = s.create_graph(ACTOR, "empty", "", None).unwrap();
    s.mark_prototype(ACTOR, &src.id).unwrap();
    let tgt = s.create_graph(ACTOR, "tgt", "", None).unwrap();

    let before = s.graph_log(&tgt.id).unwrap().len();
    let mapping = s.clone(ACTOR, &src.id, &tgt.id).unwrap();
    assert!(mapping.is_empty());

    let log = s.graph_log(&tgt.id).unwrap();
    let clone_events: Vec<_> = log.iter().filter(|e| e.kind == "clone").collect();
    assert_eq!(clone_events.len(), 1);
    assert_eq!(log.len(), before + 1, "clone appends exactly one event");
}

#[test]
fn graph_log_records_structural_and_status_events_with_monotonic_seq() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "g", "", None).unwrap();
    let a = s.add_node(ACTOR, &g.id, "n", &json!({})).unwrap();
    s.add_edge(ACTOR, &g.id, &a.id, &g.omega).unwrap();
    s.claim(ACTOR, &a.id).unwrap();

    let log = s.graph_log(&g.id).unwrap();
    let kinds: Vec<&str> = log.iter().map(|e| e.kind.as_str()).collect();
    assert_eq!(
        kinds,
        vec![
            "graph_created",
            "node_added",
            "node_added",
            "edge_added",
            "status_changed"
        ]
    );
    // seq is 0,1,2,... and strictly increasing.
    for (i, entry) in log.iter().enumerate() {
        assert_eq!(entry.seq, i as i64);
    }

    // The claim also appears in the node's own log.
    let node_log = s.node_log(&a.id).unwrap();
    assert_eq!(node_log.len(), 1);
    assert_eq!(node_log[0].kind, "status_changed");
    assert_eq!(node_log[0].seq, 0);
}

#[test]
fn graph_log_filtered_applies_since_limit_and_kind() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "g", "", None).unwrap();
    let a = s.add_node(ACTOR, &g.id, "n", &json!({})).unwrap();
    s.add_edge(ACTOR, &g.id, &a.id, &g.omega).unwrap();
    s.claim(ACTOR, &a.id).unwrap();
    // Full log: graph_created(0), node_added(1), node_added(2), edge_added(3), status_changed(4).
    let full = s.graph_log(&g.id).unwrap();
    assert_eq!(full.len(), 5);

    // since: strictly greater than the cursor.
    let after1 = s
        .graph_log_filtered(
            &g.id,
            &LogFilter {
                since: Some(1),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        after1.iter().map(|e| e.seq).collect::<Vec<_>>(),
        vec![2, 3, 4]
    );

    // limit: oldest first, bounded.
    let first2 = s
        .graph_log_filtered(
            &g.id,
            &LogFilter {
                limit: Some(2),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(first2.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![0, 1]);

    // kind: OR allowlist.
    let adds = s
        .graph_log_filtered(
            &g.id,
            &LogFilter {
                kinds: vec!["node_added".into(), "edge_added".into()],
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        adds.iter().map(|e| e.kind.as_str()).collect::<Vec<_>>(),
        vec!["node_added", "node_added", "edge_added"]
    );

    // Composed: since + kind + limit.
    let composed = s
        .graph_log_filtered(
            &g.id,
            &LogFilter {
                since: Some(1),
                limit: Some(1),
                kinds: vec!["node_added".into()],
            },
        )
        .unwrap();
    assert_eq!(composed.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![2]);

    // Default filter equals the unfiltered read.
    let all = s.graph_log_filtered(&g.id, &LogFilter::default()).unwrap();
    assert_eq!(all.len(), 5);
}

#[test]
fn graph_edit_is_partial() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "orig", "origdesc", None).unwrap();

    s.edit_graph(ACTOR, &g.id, Some("renamed"), None).unwrap();
    let got = s.get_graph(&g.id).unwrap().unwrap();
    assert_eq!(got.name, "renamed");
    assert_eq!(
        got.description, "origdesc",
        "None must leave description unchanged"
    );

    s.edit_graph(ACTOR, &g.id, None, Some("newdesc")).unwrap();
    let got = s.get_graph(&g.id).unwrap().unwrap();
    assert_eq!(got.name, "renamed", "None must leave name unchanged");
    assert_eq!(got.description, "newdesc");
}

#[test]
fn discovery_reads_list_graphs_and_nodes() {
    let mut s = store();
    let g1 = s.create_graph(ACTOR, "one", "", None).unwrap();
    let g2 = s.create_graph(ACTOR, "two", "", None).unwrap();
    let a = s.add_node(ACTOR, &g1.id, "n", &json!({"n": "a"})).unwrap();
    let b = s.add_node(ACTOR, &g1.id, "n", &json!({"n": "b"})).unwrap();
    s.tombstone_node(ACTOR, &b.id).unwrap();

    let graph_ids: Vec<_> = s.list_graphs().unwrap().into_iter().map(|g| g.id).collect();
    assert!(graph_ids.contains(&g1.id) && graph_ids.contains(&g2.id));

    // g1 has omega + a + (tombstoned b). Default excludes b.
    let active: Vec<_> = s
        .list_nodes(&g1.id, false)
        .unwrap()
        .into_iter()
        .map(|n| n.id)
        .collect();
    assert!(active.contains(&g1.omega) && active.contains(&a.id));
    assert!(!active.contains(&b.id));

    // With the flag, the tombstoned node reappears.
    let all: Vec<_> = s
        .list_nodes(&g1.id, true)
        .unwrap()
        .into_iter()
        .map(|n| n.id)
        .collect();
    assert!(all.contains(&b.id));
}

#[test]
fn same_content_nodes_get_distinct_ids() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "g", "", None).unwrap();
    let a = s
        .add_node(ACTOR, &g.id, "n", &json!({"same": true}))
        .unwrap();
    let b = s
        .add_node(ACTOR, &g.id, "n", &json!({"same": true}))
        .unwrap();
    assert_ne!(a.id, b.id);
}

#[test]
fn claim_next_takes_the_smallest_ready_node_then_none() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "g", "", None).unwrap();
    let a = s
        .add_node(ACTOR, &g.id, "alpha", &json!({"n": "a"}))
        .unwrap();
    s.add_edge(ACTOR, &g.id, &a.id, &g.omega).unwrap();

    // Only `a` is ready (omega waits on it); claim-next returns it, now claimed.
    let first = s.claim_next(ACTOR, &g.id).unwrap().unwrap();
    assert_eq!(first.id, a.id);
    assert_eq!(first.name, "alpha");
    assert_eq!(first.status, Status::Claimed);

    // Nothing else is ready while `a` is claimed.
    assert!(s.claim_next(ACTOR, &g.id).unwrap().is_none());

    // Closing `a` unblocks omega, which claim-next then hands out.
    s.close(ACTOR, &a.id, Status::Done, None).unwrap();
    let second = s.claim_next(ACTOR, &g.id).unwrap().unwrap();
    assert_eq!(second.id, g.omega);
    assert_eq!(second.status, Status::Claimed);

    // Now the whole graph is drained.
    assert!(s.claim_next(ACTOR, &g.id).unwrap().is_none());
}

#[test]
fn claim_next_is_deterministic_smallest_id() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "g", "", None).unwrap();
    // Two independent roots, both ready at once.
    let a = s.add_node(ACTOR, &g.id, "a", &json!({"n": "a"})).unwrap();
    let b = s.add_node(ACTOR, &g.id, "b", &json!({"n": "b"})).unwrap();
    s.add_edge(ACTOR, &g.id, &a.id, &g.omega).unwrap();
    s.add_edge(ACTOR, &g.id, &b.id, &g.omega).unwrap();

    let smaller = if a.id.as_str() < b.id.as_str() {
        &a.id
    } else {
        &b.id
    };
    let picked = s.claim_next(ACTOR, &g.id).unwrap().unwrap();
    assert_eq!(&picked.id, smaller);
}

#[test]
fn import_graph_builds_nodes_and_edges_in_one_call() {
    let mut s = store();
    let (g, ids) = s
        .import_graph(
            ACTOR,
            "imported",
            "desc",
            None,
            &[
                ("a".to_string(), json!({"n": "a"})),
                ("b".to_string(), json!({"n": "b"})),
            ],
            &[
                ("a".to_string(), "b".to_string()),
                ("b".to_string(), "omega".to_string()),
            ],
        )
        .unwrap();

    // The graph and its omega exist.
    assert_eq!(s.get_graph(&g.id).unwrap().unwrap().name, "imported");

    let map: std::collections::HashMap<_, _> = ids.iter().cloned().collect();
    assert!(map.contains_key("a") && map.contains_key("b") && map.contains_key("omega"));
    assert_eq!(map["omega"], g.omega);

    // Both named nodes exist with the right names.
    assert_eq!(s.get_node(&map["a"]).unwrap().unwrap().name, "a");
    assert_eq!(s.get_node(&map["b"]).unwrap().unwrap().name, "b");

    // Edges a→b→omega: only `a` is a ready root.
    assert_eq!(s.ready_set(&g.id).unwrap(), vec![map["a"].clone()]);
    s.claim(ACTOR, &map["a"]).unwrap();
    s.close(ACTOR, &map["a"], Status::Done, None).unwrap();
    assert_eq!(s.ready_set(&g.id).unwrap(), vec![map["b"].clone()]);
    s.claim(ACTOR, &map["b"]).unwrap();
    s.close(ACTOR, &map["b"], Status::Done, None).unwrap();
    assert_eq!(s.ready_set(&g.id).unwrap(), vec![g.omega.clone()]);
}

#[test]
fn import_graph_rejects_duplicate_node_names() {
    let mut s = store();
    let r = s.import_graph(
        ACTOR,
        "g",
        "",
        None,
        &[
            ("dup".to_string(), json!({})),
            ("dup".to_string(), json!({})),
        ],
        &[],
    );
    assert!(matches!(r, Err(Error::Conflict(_))));
}

#[test]
fn import_graph_rejects_edge_to_unknown_node() {
    let mut s = store();
    let r = s.import_graph(
        ACTOR,
        "g",
        "",
        None,
        &[("a".to_string(), json!({}))],
        &[("a".to_string(), "ghost".to_string())],
    );
    assert!(matches!(r, Err(Error::Conflict(_))));
}

#[test]
fn claim_sets_a_lease_that_transitions_clear() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "g", "", None).unwrap();
    let a = s.add_node(ACTOR, &g.id, "n", &json!({})).unwrap();

    // Fresh node has no lease.
    assert_eq!(s.get_node(&a.id).unwrap().unwrap().lease_expires_at, None);

    // Claiming stamps a future lease.
    s.claim(ACTOR, &a.id).unwrap();
    let lease = s.get_node(&a.id).unwrap().unwrap().lease_expires_at;
    assert!(lease.is_some(), "claim must set a lease");

    // Releasing clears it.
    s.release(ACTOR, &a.id).unwrap();
    assert_eq!(s.get_node(&a.id).unwrap().unwrap().lease_expires_at, None);

    // Closing a claimed node also clears it.
    s.claim(ACTOR, &a.id).unwrap();
    assert!(
        s.get_node(&a.id)
            .unwrap()
            .unwrap()
            .lease_expires_at
            .is_some()
    );
    s.close(ACTOR, &a.id, Status::Done, None).unwrap();
    assert_eq!(s.get_node(&a.id).unwrap().unwrap().lease_expires_at, None);
}

#[test]
fn claim_next_returns_a_node_carrying_its_lease() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "g", "", None).unwrap();
    let a = s.add_node(ACTOR, &g.id, "n", &json!({})).unwrap();
    s.add_edge(ACTOR, &g.id, &a.id, &g.omega).unwrap();

    let claimed = s.claim_next(ACTOR, &g.id).unwrap().unwrap();
    assert_eq!(claimed.id, a.id);
    assert!(
        claimed.lease_expires_at.is_some(),
        "claim_next must carry the lease"
    );
}

#[test]
fn heartbeat_errors_on_a_non_claimed_node() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "g", "", None).unwrap();
    let a = s.add_node(ACTOR, &g.id, "n", &json!({})).unwrap();

    // Open, never claimed.
    assert!(matches!(s.heartbeat(ACTOR, &a.id), Err(Error::Conflict(_))));

    // Claimed then closed is no longer claimable-for-heartbeat.
    s.claim(ACTOR, &a.id).unwrap();
    s.close(ACTOR, &a.id, Status::Done, None).unwrap();
    assert!(matches!(s.heartbeat(ACTOR, &a.id), Err(Error::Conflict(_))));
}

#[test]
fn heartbeat_extends_a_claimed_lease() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "g", "", None).unwrap();
    let a = s.add_node(ACTOR, &g.id, "n", &json!({})).unwrap();
    s.claim(ACTOR, &a.id).unwrap();
    let first = s
        .get_node(&a.id)
        .unwrap()
        .unwrap()
        .lease_expires_at
        .unwrap();

    // A second heartbeat sets a lease no earlier than the claim's.
    s.heartbeat(ACTOR, &a.id).unwrap();
    let second = s
        .get_node(&a.id)
        .unwrap()
        .unwrap()
        .lease_expires_at
        .unwrap();
    assert!(second >= first, "heartbeat must not shorten the lease");
    assert_eq!(s.get_node(&a.id).unwrap().unwrap().status, Status::Claimed);
}

#[test]
fn close_stores_output_and_omitting_it_leaves_none() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "g", "", None).unwrap();
    let with = s.add_node(ACTOR, &g.id, "with", &json!({})).unwrap();
    let without = s.add_node(ACTOR, &g.id, "without", &json!({})).unwrap();

    // Closing with an output stores it verbatim.
    s.close(ACTOR, &with.id, Status::Done, Some(&json!({"x": 1})))
        .unwrap();
    assert_eq!(
        s.get_node(&with.id).unwrap().unwrap().output,
        Some(json!({"x": 1}))
    );

    // Closing without an output leaves it null.
    s.close(ACTOR, &without.id, Status::Done, None).unwrap();
    assert_eq!(s.get_node(&without.id).unwrap().unwrap().output, None);
}

#[test]
fn reopen_then_close_overwrites_output() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "g", "", None).unwrap();
    let a = s.add_node(ACTOR, &g.id, "n", &json!({})).unwrap();

    s.close(ACTOR, &a.id, Status::Done, Some(&json!({"v": 1})))
        .unwrap();
    assert_eq!(
        s.get_node(&a.id).unwrap().unwrap().output,
        Some(json!({"v": 1}))
    );

    // A re-close with no output leaves the prior output in place.
    s.reopen(ACTOR, &a.id).unwrap();
    s.close(ACTOR, &a.id, Status::Done, None).unwrap();
    assert_eq!(
        s.get_node(&a.id).unwrap().unwrap().output,
        Some(json!({"v": 1}))
    );

    // A re-close with a new output overwrites (one output per node).
    s.reopen(ACTOR, &a.id).unwrap();
    s.close(ACTOR, &a.id, Status::Done, Some(&json!({"v": 2})))
        .unwrap();
    assert_eq!(
        s.get_node(&a.id).unwrap().unwrap().output,
        Some(json!({"v": 2}))
    );
}

#[test]
fn inputs_returns_predecessor_outputs_by_id() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "g", "", None).unwrap();
    let a = s.add_node(ACTOR, &g.id, "a", &json!({})).unwrap();
    let b = s.add_node(ACTOR, &g.id, "b", &json!({})).unwrap();
    let c = s.add_node(ACTOR, &g.id, "c", &json!({})).unwrap();
    s.add_edge(ACTOR, &g.id, &a.id, &c.id).unwrap();
    s.add_edge(ACTOR, &g.id, &b.id, &c.id).unwrap();

    // a closes with an output; b closes without one.
    s.close(ACTOR, &a.id, Status::Done, Some(&json!({"x": 1})))
        .unwrap();
    s.close(ACTOR, &b.id, Status::Done, None).unwrap();

    // inputs(c) lists both predecessors, ordered by id, carrying their outputs.
    let mut expected = vec![
        (a.id.clone(), "a".to_string(), Some(json!({"x": 1}))),
        (b.id.clone(), "b".to_string(), None),
    ];
    expected.sort_by(|l, r| l.0.as_str().cmp(r.0.as_str()));
    assert_eq!(s.inputs(&c.id).unwrap(), expected);

    // A node with no predecessors has no inputs.
    assert!(s.inputs(&a.id).unwrap().is_empty());
}

#[test]
fn checkpoint_runs_without_error() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "g", "", None).unwrap();
    s.add_node(ACTOR, &g.id, "n", &json!({})).unwrap();
    s.checkpoint().unwrap();
}

// --- notes (spec-notes) ---------------------------------------------------

#[test]
fn add_note_is_blocked_by_the_seal() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "g", "", None).unwrap();
    let a = s.add_node(ACTOR, &g.id, "a", &json!({})).unwrap();
    s.seal(ACTOR, &g.id).unwrap();
    assert!(matches!(
        s.add_note(ACTOR, &a.id, "deviation", &json!({"why": "x"})),
        Err(Error::Sealed)
    ));
}

#[test]
fn add_note_succeeds_on_open_claimed_and_closed_nodes() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "g", "", None).unwrap();

    // Open.
    let open = s.add_node(ACTOR, &g.id, "open", &json!({})).unwrap();
    let entry = s.add_note(ACTOR, &open.id, "t", &json!({"n": 1})).unwrap();
    assert_eq!(entry.kind, "note");
    assert_eq!(entry.topic.as_deref(), Some("t"));
    assert_eq!(entry.actor, ACTOR);
    assert_eq!(entry.data, json!({"n": 1}));

    // Claimed.
    let claimed = s.add_node(ACTOR, &g.id, "claimed", &json!({})).unwrap();
    s.claim(ACTOR, &claimed.id).unwrap();
    s.add_note(ACTOR, &claimed.id, "t", &json!({})).unwrap();

    // Closed.
    let closed = s.add_node(ACTOR, &g.id, "closed", &json!({})).unwrap();
    s.claim(ACTOR, &closed.id).unwrap();
    s.close(ACTOR, &closed.id, Status::Done, None).unwrap();
    s.add_note(ACTOR, &closed.id, "t", &json!({})).unwrap();

    assert_eq!(s.node_notes(&claimed.id, None).unwrap().len(), 1);
    assert_eq!(s.node_notes(&closed.id, None).unwrap().len(), 1);
}

#[test]
fn add_note_on_absent_or_tombstoned_node_is_not_found() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "g", "", None).unwrap();

    // Absent.
    let ghost = cog_core::HashId::from_stored("nope");
    assert!(matches!(
        s.add_note(ACTOR, &ghost, "t", &json!({})),
        Err(Error::NotFound(_))
    ));

    // A note lands, then the node is tombstoned: further notes are rejected but
    // the retained log still reads back.
    let a = s.add_node(ACTOR, &g.id, "a", &json!({})).unwrap();
    s.add_note(ACTOR, &a.id, "t", &json!({"keep": true}))
        .unwrap();
    s.tombstone_node(ACTOR, &a.id).unwrap();
    assert!(matches!(
        s.add_note(ACTOR, &a.id, "t", &json!({})),
        Err(Error::NotFound(_))
    ));
    let notes = s.node_notes(&a.id, None).unwrap();
    assert_eq!(notes.len(), 1, "a tombstoned node's log is retained");
    assert_eq!(notes[0].data, json!({"keep": true}));
}

#[test]
fn add_note_rejects_an_invalid_topic() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "g", "", None).unwrap();
    let a = s.add_node(ACTOR, &g.id, "a", &json!({})).unwrap();
    assert!(matches!(
        s.add_note(ACTOR, &a.id, "", &json!({})),
        Err(Error::InvalidTopic(_))
    ));
    let too_long = "a".repeat(65);
    assert!(matches!(
        s.add_note(ACTOR, &a.id, &too_long, &json!({})),
        Err(Error::InvalidTopic(_))
    ));
}

#[test]
fn graph_note_is_owned_by_graph_and_appears_in_its_log() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "g", "", None).unwrap();

    let entry = s
        .add_graph_note(
            "operator",
            &g.id,
            "decision",
            &json!({"why": "shared context"}),
        )
        .unwrap();
    assert_eq!(entry.actor, "operator");
    assert_eq!(entry.kind, "note");
    assert_eq!(entry.topic.as_deref(), Some("decision"));
    assert_eq!(entry.data, json!({"why": "shared context"}));

    let notes = s.graph_notes(&g.id, None).unwrap();
    assert_eq!(notes, vec![entry.clone()]);
    assert!(s.graph_log(&g.id).unwrap().contains(&entry));
    assert!(s.node_notes(&g.omega, None).unwrap().is_empty());
}

#[test]
fn graph_notes_filter_topic_and_empty_means_unfiltered() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "g", "", None).unwrap();
    s.add_graph_note(ACTOR, &g.id, "decision", &json!({"i": 0}))
        .unwrap();
    s.add_graph_note(ACTOR, &g.id, "progress", &json!({"i": 1}))
        .unwrap();

    assert_eq!(s.graph_notes(&g.id, None).unwrap().len(), 2);
    assert_eq!(s.graph_notes(&g.id, Some("")).unwrap().len(), 2);
    let decisions = s.graph_notes(&g.id, Some("decision")).unwrap();
    assert_eq!(decisions.len(), 1);
    assert_eq!(decisions[0].data, json!({"i": 0}));
}

#[test]
fn graph_note_rejects_absent_sealed_and_invalid_topic() {
    let mut s = store();
    let ghost = cog_core::HashId::from_stored("nope");
    assert!(matches!(
        s.add_graph_note(ACTOR, &ghost, "t", &json!({})),
        Err(Error::NotFound("graph"))
    ));

    let g = s.create_graph(ACTOR, "g", "", None).unwrap();
    assert!(matches!(
        s.add_graph_note(ACTOR, &g.id, "", &json!({})),
        Err(Error::InvalidTopic(_))
    ));
    s.seal(ACTOR, &g.id).unwrap();
    assert!(matches!(
        s.add_graph_note(ACTOR, &g.id, "t", &json!({})),
        Err(Error::Sealed)
    ));
}

#[test]
fn node_notes_filters_by_topic_and_treats_empty_as_absent() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "g", "", None).unwrap();
    let a = s.add_node(ACTOR, &g.id, "a", &json!({})).unwrap();
    s.add_note(ACTOR, &a.id, "deviation", &json!({"i": 0}))
        .unwrap();
    s.add_note(ACTOR, &a.id, "decision", &json!({"i": 1}))
        .unwrap();
    s.add_note(ACTOR, &a.id, "deviation", &json!({"i": 2}))
        .unwrap();

    // No filter and empty-topic filter both return every note, seq-ordered.
    let all = s.node_notes(&a.id, None).unwrap();
    assert_eq!(all.len(), 3);
    assert!(all.windows(2).all(|w| w[0].seq < w[1].seq));
    assert_eq!(s.node_notes(&a.id, Some("")).unwrap().len(), 3);

    // A topic filter narrows to matching notes.
    let dev = s.node_notes(&a.id, Some("deviation")).unwrap();
    assert_eq!(dev.len(), 2);
    assert!(dev.iter().all(|e| e.topic.as_deref() == Some("deviation")));
}

#[test]
fn graph_node_notes_groups_by_node_in_creation_order() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "g", "", None).unwrap();
    let a = s.add_node(ACTOR, &g.id, "a", &json!({})).unwrap();
    let b = s.add_node(ACTOR, &g.id, "b", &json!({})).unwrap();
    // c is created but gets no note — it must be omitted.
    let _c = s.add_node(ACTOR, &g.id, "c", &json!({})).unwrap();

    // Notes interleaved across nodes; grouping and seq order must still hold.
    s.add_note(ACTOR, &b.id, "t", &json!({"b": 0})).unwrap();
    s.add_note(ACTOR, &a.id, "t", &json!({"a": 0})).unwrap();
    s.add_note(ACTOR, &a.id, "t", &json!({"a": 1})).unwrap();

    let groups = s.graph_node_notes(&g.id, None).unwrap();
    // Two groups, ordered by node creation order (a before b); c omitted.
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].node, a.id);
    assert_eq!(groups[0].name, "a");
    assert_eq!(groups[1].node, b.id);

    // a's two notes are seq-ordered within the group.
    assert_eq!(groups[0].notes.len(), 2);
    assert!(groups[0].notes[0].seq < groups[0].notes[1].seq);
    assert_eq!(groups[0].notes[0].data, json!({"a": 0}));
    assert_eq!(groups[1].notes.len(), 1);
}

#[test]
fn graph_node_notes_omits_tombstoned_nodes_and_filters_by_topic() {
    let mut s = store();
    let g = s.create_graph(ACTOR, "g", "", None).unwrap();
    let a = s.add_node(ACTOR, &g.id, "a", &json!({})).unwrap();
    let b = s.add_node(ACTOR, &g.id, "b", &json!({})).unwrap();
    s.add_note(ACTOR, &a.id, "deviation", &json!({})).unwrap();
    s.add_note(ACTOR, &a.id, "decision", &json!({})).unwrap();
    s.add_note(ACTOR, &b.id, "deviation", &json!({})).unwrap();

    // Tombstoning b drops its group entirely.
    s.tombstone_node(ACTOR, &b.id).unwrap();
    let all = s.graph_node_notes(&g.id, None).unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].node, a.id);

    // Topic filter applies per group; empty topic == no filter.
    let dev = s.graph_node_notes(&g.id, Some("deviation")).unwrap();
    assert_eq!(dev.len(), 1);
    assert_eq!(dev[0].notes.len(), 1);
    assert_eq!(dev[0].notes[0].topic.as_deref(), Some("deviation"));
    assert_eq!(
        s.graph_node_notes(&g.id, Some("")).unwrap()[0].notes.len(),
        2
    );
}

#[test]
fn configured_topics_gate_both_node_and_graph_note_writes() {
    let valid_topics = BTreeSet::from(["decision".to_owned()]);
    let mut s = Store::open_in_memory_with_valid_note_topics(Some(valid_topics)).unwrap();
    let g = s.create_graph(ACTOR, "g", "", None).unwrap();
    let a = s.add_node(ACTOR, &g.id, "a", &json!({})).unwrap();

    s.add_graph_note(ACTOR, &g.id, "decision", &json!({}))
        .unwrap();
    s.add_note(ACTOR, &a.id, "decision", &json!({})).unwrap();

    assert!(matches!(
        s.add_graph_note(ACTOR, &g.id, "progress", &json!({})),
        Err(Error::InvalidTopic(TopicError::NotAllowed(topic))) if topic == "progress"
    ));
    assert!(matches!(
        s.add_note(ACTOR, &a.id, "progress", &json!({})),
        Err(Error::InvalidTopic(TopicError::NotAllowed(topic))) if topic == "progress"
    ));
}

#[test]
fn valid_note_topics_reports_effective_policy_in_sorted_order() {
    assert_eq!(store().valid_note_topics(), None);

    let valid_topics = BTreeSet::from(["verification".to_owned(), "decision".to_owned()]);
    let s = Store::open_in_memory_with_valid_note_topics(Some(valid_topics)).unwrap();
    assert_eq!(
        s.valid_note_topics(),
        Some(vec!["decision".to_owned(), "verification".to_owned()])
    );
}

#[test]
fn configured_topics_do_not_revalidate_existing_history() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cog.db");
    let (graph, node) = {
        let mut s = Store::open(&path).unwrap();
        let graph = s.create_graph(ACTOR, "g", "", None).unwrap();
        let node = s.add_node(ACTOR, &graph.id, "a", &json!({})).unwrap();
        s.add_graph_note(ACTOR, &graph.id, "legacy-topic", &json!({"old": true}))
            .unwrap();
        s.add_note(ACTOR, &node.id, "legacy-topic", &json!({"old": true}))
            .unwrap();
        (graph.id, node.id)
    };

    let valid_topics = BTreeSet::from(["decision".to_owned()]);
    let mut s = Store::open_with_valid_note_topics(&path, Some(valid_topics)).unwrap();
    assert_eq!(
        s.graph_notes(&graph, Some("legacy-topic")).unwrap().len(),
        1
    );
    assert_eq!(s.node_notes(&node, Some("legacy-topic")).unwrap().len(), 1);
    assert!(matches!(
        s.add_note(ACTOR, &node, "legacy-topic", &json!({})),
        Err(Error::InvalidTopic(TopicError::NotAllowed(_)))
    ));
}
