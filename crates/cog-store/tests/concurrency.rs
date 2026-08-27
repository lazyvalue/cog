//! Multi-connection concurrency tests over a shared on-disk database. These prove
//! the WAL + `BEGIN IMMEDIATE` + `busy_timeout` design from spec-storage: a
//! contended writer waits and then fails cleanly on the compare-and-swap, and a
//! leaked `SQLITE_BUSY` (surfacing as `Error::Sqlite`) would mean the design broke.

use std::collections::HashSet;
use std::sync::{Arc, Barrier};
use std::thread;

use cog_store::{Error, Store};
use serde_json::json;

const ACTOR: &str = "setup";
const N: usize = 8;

#[test]
fn exactly_one_of_many_claims_wins_and_none_hit_sqlite_busy() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cog.db");

    // Seed a graph and one open node, then drop this connection.
    let node_id = {
        let mut s = Store::open(&path).unwrap();
        let g = s.create_graph(ACTOR, "g", "", None).unwrap();
        s.add_node(ACTOR, &g.id, "n", &json!({"n": "contended"}))
            .unwrap()
            .id
    };

    // All threads open their own Store on the same file and race to claim, released
    // together by the barrier so the writes actually contend.
    let barrier = Arc::new(Barrier::new(N));
    let handles: Vec<_> = (0..N)
        .map(|i| {
            let barrier = Arc::clone(&barrier);
            let path = path.clone();
            let node = node_id.clone();
            thread::spawn(move || {
                let mut s = Store::open(&path).unwrap();
                barrier.wait();
                s.claim(&format!("agent-{i}"), &node)
            })
        })
        .collect();

    let mut winners = 0usize;
    for h in handles {
        match h.join().unwrap() {
            Ok(()) => winners += 1,
            Err(Error::Conflict(_)) => {}
            Err(Error::Sqlite(e)) => {
                panic!("leaked SQLITE_BUSY: the immediate-tx/busy_timeout design failed: {e}")
            }
            Err(other) => panic!("unexpected error from claim: {other:?}"),
        }
    }
    assert_eq!(winners, 1, "exactly one racing claim must win");
}

#[test]
fn concurrent_add_node_all_succeed_with_distinct_ids() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cog.db");

    let graph_id = {
        let mut s = Store::open(&path).unwrap();
        s.create_graph(ACTOR, "g", "", None).unwrap().id
    };

    let barrier = Arc::new(Barrier::new(N));
    let handles: Vec<_> = (0..N)
        .map(|i| {
            let barrier = Arc::clone(&barrier);
            let path = path.clone();
            let graph = graph_id.clone();
            thread::spawn(move || {
                let mut s = Store::open(&path).unwrap();
                barrier.wait();
                s.add_node(&format!("agent-{i}"), &graph, "n", &json!({"i": i}))
            })
        })
        .collect();

    let mut ids = HashSet::new();
    for h in handles {
        match h.join().unwrap() {
            Ok(node) => assert!(
                ids.insert(node.id),
                "concurrent add_node must yield distinct ids"
            ),
            Err(Error::Sqlite(e)) => panic!("leaked SQLITE_BUSY during concurrent add_node: {e}"),
            Err(other) => panic!("concurrent add_node must not fail: {other:?}"),
        }
    }
    assert_eq!(ids.len(), N, "every concurrent add_node must commit");
}
