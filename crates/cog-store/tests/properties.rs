//! Property tests over random small DAGs. For each generated graph we recompute
//! the invariants independently in Rust from the base facts we inserted, then
//! assert the store's derivation views agree. See spec-graph / spec-storage.

use std::collections::{HashMap, HashSet, VecDeque};

use cog_core::{Graph, HashId, Status};
use cog_store::{Error, Store};
use proptest::prelude::*;
use serde_json::json;

/// A generated acyclic graph. Node indices carry the topological order: a forward
/// edge is only allowed from a lower index to a higher one, which keeps the graph
/// acyclic by construction. `omega_targets` add edges into the graph's omega node;
/// `closed` names indices to close after wiring.
#[derive(Debug, Clone)]
struct DagSpec {
    n: usize,
    edges: Vec<(usize, usize)>,
    omega_targets: Vec<usize>,
    closed: Vec<usize>,
}

/// Generate a small DAG spec: up to 8 nodes, a handful of candidate edges, some
/// wired toward omega, and a subset closed.
fn dag_spec() -> impl Strategy<Value = DagSpec> {
    (1usize..=8).prop_flat_map(|n| {
        (
            Just(n),
            prop::collection::vec((0..n, 0..n), 0..(2 * n)),
            prop::collection::vec(0..n, 0..n),
            prop::collection::vec(0..n, 0..n),
        )
            .prop_map(|(n, edges, omega_targets, closed)| DagSpec {
                n,
                edges,
                omega_targets,
                closed,
            })
    })
}

/// The unique closing indices, deduplicated.
fn closed_set(spec: &DagSpec) -> HashSet<usize> {
    spec.closed.iter().copied().collect()
}

/// Apply a spec to a fresh in-memory store. Forward edges (`i < j`) and omega
/// edges are all acyclic, so `add_edge` accepts them; we then close the subset.
/// Returns the store, the graph, and the added node ids in index order.
fn build(spec: &DagSpec) -> (Store, Graph, Vec<HashId>) {
    let mut s = Store::open_in_memory().unwrap();
    let g = s.create_graph("t", "g", "", None).unwrap();

    let mut nodes = Vec::with_capacity(spec.n);
    for i in 0..spec.n {
        nodes.push(s.add_node("t", &g.id, "n", &json!({ "i": i })).unwrap().id);
    }
    for &(a, b) in &spec.edges {
        if a < b {
            s.add_edge("t", &g.id, &nodes[a], &nodes[b]).unwrap();
        }
    }
    for &i in &spec.omega_targets {
        s.add_edge("t", &g.id, &nodes[i], &g.omega).unwrap();
    }
    for &i in &closed_set(spec) {
        s.close("t", &nodes[i], Status::Done, None).unwrap();
    }
    (s, g, nodes)
}

/// The accepted edge set the store holds, rebuilt from the spec (which mirrors it
/// exactly, since every forward and omega edge is accepted).
fn edge_set(spec: &DagSpec, nodes: &[HashId], omega: &HashId) -> HashSet<(HashId, HashId)> {
    let mut edges = HashSet::new();
    for &(a, b) in &spec.edges {
        if a < b {
            edges.insert((nodes[a].clone(), nodes[b].clone()));
        }
    }
    for &i in &spec.omega_targets {
        edges.insert((nodes[i].clone(), omega.clone()));
    }
    edges
}

/// Successor adjacency from an edge set.
fn successors(edges: &HashSet<(HashId, HashId)>) -> HashMap<HashId, Vec<HashId>> {
    let mut adj: HashMap<HashId, Vec<HashId>> = HashMap::new();
    for (from, to) in edges {
        adj.entry(from.clone()).or_default().push(to.clone());
    }
    adj
}

/// Whether `start` has a directed path to `omega` (or is omega itself).
fn reaches(start: &HashId, omega: &HashId, adj: &HashMap<HashId, Vec<HashId>>) -> bool {
    if start == omega {
        return true;
    }
    let mut seen = HashSet::new();
    let mut queue = VecDeque::from([start.clone()]);
    while let Some(id) = queue.pop_front() {
        if !seen.insert(id.clone()) {
            continue;
        }
        for next in adj.get(&id).into_iter().flatten() {
            if next == omega {
                return true;
            }
            queue.push_back(next.clone());
        }
    }
    false
}

/// Independently recompute the ready set from the base facts: a node is ready when
/// it is open-type, reaches omega, and every predecessor is closed.
fn recompute_ready(spec: &DagSpec, nodes: &[HashId], omega: &HashId) -> HashSet<HashId> {
    let edges = edge_set(spec, nodes, omega);
    let adj = successors(&edges);

    let closed_idx = closed_set(spec);
    let closed_ids: HashSet<HashId> = closed_idx.iter().map(|&i| nodes[i].clone()).collect();

    let mut all: Vec<HashId> = nodes.to_vec();
    all.push(omega.clone());

    let mut ready = HashSet::new();
    for id in &all {
        let is_open = !closed_ids.contains(id); // omega is never in the closed set
        if !is_open || !reaches(id, omega, &adj) {
            continue;
        }
        let preds_all_closed = edges
            .iter()
            .filter(|(_, to)| to == id)
            .all(|(from, _)| closed_ids.contains(from));
        if preds_all_closed {
            ready.insert(id.clone());
        }
    }
    ready
}

proptest! {
    /// (a) ready_set matches an independent recomputation for any DAG.
    #[test]
    fn ready_set_matches_recompute(spec in dag_spec()) {
        let (s, g, nodes) = build(&spec);
        let expected = recompute_ready(&spec, &nodes, &g.omega);
        let actual: HashSet<HashId> = s.ready_set(&g.id).unwrap().into_iter().collect();
        prop_assert_eq!(actual, expected);
    }

    /// (b) the island set is exactly the non-omega-reaching nodes.
    #[test]
    fn islands_have_no_path_to_omega(spec in dag_spec()) {
        let (s, g, nodes) = build(&spec);
        let edges = edge_set(&spec, &nodes, &g.omega);
        let adj = successors(&edges);

        let mut expected = HashSet::new();
        for id in &nodes {
            if !reaches(id, &g.omega, &adj) {
                expected.insert(id.clone());
            }
        }
        let actual: HashSet<HashId> = s.islands(&g.id).unwrap().into_iter().collect();
        prop_assert_eq!(actual, expected);
    }

    /// (d) per-node is_ready agrees with the recomputation after closing a subset.
    #[test]
    fn is_ready_matches_recompute_after_closing(spec in dag_spec()) {
        let (s, g, nodes) = build(&spec);
        let ready = recompute_ready(&spec, &nodes, &g.omega);

        let mut all: Vec<HashId> = nodes.clone();
        all.push(g.omega.clone());
        for id in &all {
            prop_assert_eq!(s.is_ready(id).unwrap(), ready.contains(id));
        }
    }
}

/// Random (possibly cyclic) candidate edges over a fixed node set.
fn edge_soup() -> impl Strategy<Value = (usize, Vec<(usize, usize)>)> {
    (2usize..=8).prop_flat_map(|n| {
        (Just(n), prop::collection::vec((0..n, 0..n), 0..(3 * n)))
    })
}

proptest! {
    /// (c) add_edge never leaves a cycle: whatever it accepts is a DAG, verified by
    /// an independent topological sort (Kahn's algorithm).
    #[test]
    fn accepted_edges_form_a_dag((n, candidates) in edge_soup()) {
        let mut s = Store::open_in_memory().unwrap();
        let g = s.create_graph("t", "g", "", None).unwrap();
        let nodes: Vec<HashId> = (0..n)
            .map(|i| s.add_node("t", &g.id, "n", &json!({ "i": i })).unwrap().id)
            .collect();

        let mut accepted: HashSet<(usize, usize)> = HashSet::new();
        for (a, b) in candidates {
            match s.add_edge("t", &g.id, &nodes[a], &nodes[b]) {
                Ok(()) => { accepted.insert((a, b)); }
                Err(Error::Cycle) | Err(Error::Conflict(_)) => {}
                Err(other) => prop_assert!(false, "unexpected add_edge error: {:?}", other),
            }
        }

        // Kahn's algorithm: a graph is acyclic iff every node is eventually removed.
        let mut indegree = vec![0usize; n];
        let mut out: HashMap<usize, Vec<usize>> = HashMap::new();
        for &(a, b) in &accepted {
            indegree[b] += 1;
            out.entry(a).or_default().push(b);
        }
        let mut queue: VecDeque<usize> = (0..n).filter(|&i| indegree[i] == 0).collect();
        let mut removed = 0usize;
        while let Some(v) = queue.pop_front() {
            removed += 1;
            for &w in out.get(&v).into_iter().flatten() {
                indegree[w] -= 1;
                if indegree[w] == 0 {
                    queue.push_back(w);
                }
            }
        }
        prop_assert_eq!(removed, n, "accepted edges must form a DAG");
    }
}
