//! Pure graph rendering.
//!
//! Formats a graph's nodes, edges, and node statuses as text in one of two
//! modes: `ascii` (a readable dependency listing) and `mermaid` (a flowchart).
//! Per spec-render, it stores nothing and derives nothing — it is formatting
//! over base facts. Node labels are the id and status only; `content` is opaque
//! (spec-graph) and is never read. The caller passes only non-tombstoned nodes
//! and edges; this module does not filter.

use std::collections::{BTreeMap, BTreeSet};

use crate::model::{Edge, Graph, Node};

/// Which text form to render.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Ascii,
    Mermaid,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Ascii => "ascii",
            Mode::Mermaid => "mermaid",
        }
    }

    /// Parse a mode from its request string.
    pub fn from_str(s: &str) -> Option<Mode> {
        match s {
            "ascii" => Some(Mode::Ascii),
            "mermaid" => Some(Mode::Mermaid),
            _ => None,
        }
    }
}

/// Render `graph`'s `nodes` and `edges` to text in `mode`. Pure and
/// deterministic: nodes are emitted in topological order (roots first), ties
/// broken by id, so the same graph always renders identically. Edges that
/// reference an id absent from `nodes` are skipped.
pub fn render(graph: &Graph, nodes: &[Node], edges: &[Edge], mode: Mode) -> String {
    let known: BTreeSet<&str> = nodes.iter().map(|n| n.id.as_str()).collect();

    // Successors per node id, in a stable (sorted, deduped) order. Only edges
    // whose endpoints are both known nodes count.
    let mut succ: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for n in nodes {
        succ.entry(n.id.as_str()).or_default();
    }
    for e in edges {
        let (from, to) = (e.from.as_str(), e.to.as_str());
        if known.contains(from) && known.contains(to) {
            succ.entry(from).or_default().insert(to);
        }
    }

    let order = topo_order(nodes, &succ);
    let status_of: BTreeMap<&str, &str> =
        nodes.iter().map(|n| (n.id.as_str(), n.status.as_str())).collect();
    let name_of: BTreeMap<&str, &str> =
        nodes.iter().map(|n| (n.id.as_str(), n.name.as_str())).collect();
    let omega = graph.omega.as_str();

    match mode {
        Mode::Ascii => to_ascii(&succ, &status_of, &name_of, omega),
        Mode::Mermaid => to_mermaid(&order, &succ, &status_of, &name_of, omega),
    }
}

/// The display label for `id`: its name, or the id itself when the name is empty
/// (so a node never renders blank while names are being backfilled).
fn label_of<'a>(id: &'a str, name_of: &BTreeMap<&'a str, &'a str>) -> &'a str {
    match name_of.get(id).copied() {
        Some(name) if !name.is_empty() => name,
        _ => id,
    }
}

/// Kahn topological order over `succ`, ties broken by id so the result is
/// deterministic. On a cycle (no zero-indegree node remains) the leftover nodes
/// are appended in id order so every node is always emitted.
fn topo_order<'a>(
    nodes: &'a [Node],
    succ: &BTreeMap<&'a str, BTreeSet<&'a str>>,
) -> Vec<&'a str> {
    let mut indegree: BTreeMap<&str, usize> = nodes.iter().map(|n| (n.id.as_str(), 0)).collect();
    for tos in succ.values() {
        for &to in tos {
            *indegree.entry(to).or_default() += 1;
        }
    }

    // BTreeSet keeps the ready frontier ordered by id for stable tie-breaking.
    let mut ready: BTreeSet<&str> =
        indegree.iter().filter(|&(_, &d)| d == 0).map(|(&id, _)| id).collect();
    let mut order: Vec<&str> = Vec::with_capacity(nodes.len());

    while let Some(&id) = ready.iter().next() {
        ready.remove(id);
        order.push(id);
        if let Some(tos) = succ.get(id) {
            for &to in tos {
                let d = indegree.get_mut(to).expect("edge endpoint is a known node");
                *d -= 1;
                if *d == 0 {
                    ready.insert(to);
                }
            }
        }
    }

    // Any node left in a cycle: append in id order for a total, stable order.
    for &id in indegree.keys() {
        if !order.contains(&id) {
            order.push(id);
        }
    }
    order
}

/// A top-down dependency tree: each root at the margin, children indented under
/// their parent with `├─`/`└─`/`│` connectors. A DAG node reached by more than
/// one parent is drawn once and shown as `(↑ seen)` afterward, so every edge is
/// represented without redrawing subtrees. Nodes unreachable from any root (an
/// island, or a cycle remnant) are printed as their own roots so nothing is lost.
fn to_ascii<'a>(
    succ: &BTreeMap<&'a str, BTreeSet<&'a str>>,
    status_of: &BTreeMap<&'a str, &'a str>,
    name_of: &BTreeMap<&'a str, &'a str>,
    omega: &str,
) -> String {
    let mut has_incoming: BTreeSet<&str> = BTreeSet::new();
    for tos in succ.values() {
        has_incoming.extend(tos.iter().copied());
    }

    let mut out = String::from("graph (dependency tree)\n");
    let mut visited: BTreeSet<&str> = BTreeSet::new();

    // Real roots first (id order via the sorted status_of keys), then any node the
    // roots did not reach.
    for &id in status_of.keys() {
        if !has_incoming.contains(id) {
            walk_tree(id, "", true, true, &mut out, &mut visited, succ, status_of, name_of, omega);
        }
    }
    for &id in status_of.keys() {
        if !visited.contains(id) {
            walk_tree(id, "", true, true, &mut out, &mut visited, succ, status_of, name_of, omega);
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn walk_tree<'a>(
    id: &'a str,
    prefix: &str,
    is_last: bool,
    is_root: bool,
    out: &mut String,
    visited: &mut BTreeSet<&'a str>,
    succ: &BTreeMap<&'a str, BTreeSet<&'a str>>,
    status_of: &BTreeMap<&'a str, &'a str>,
    name_of: &BTreeMap<&'a str, &'a str>,
    omega: &str,
) {
    let status = status_of.get(id).copied().unwrap_or("unknown");
    let omark = if id == omega { " (omega)" } else { "" };
    let label = format!("{} [{status}]{omark}", label_of(id, name_of));

    if is_root {
        out.push_str(&label);
        out.push('\n');
    } else {
        out.push_str(prefix);
        out.push_str(if is_last { "└─ " } else { "├─ " });
        out.push_str(&label);
        if visited.contains(id) {
            out.push_str(" (↑ seen)\n");
            return;
        }
        out.push('\n');
    }
    visited.insert(id);

    let children: Vec<&str> = succ.get(id).map(|s| s.iter().copied().collect()).unwrap_or_default();
    let child_prefix = if is_root {
        String::new()
    } else {
        format!("{prefix}{}", if is_last { "   " } else { "│  " })
    };
    let n = children.len();
    for (i, &c) in children.iter().enumerate() {
        walk_tree(c, &child_prefix, i + 1 == n, false, out, visited, succ, status_of, name_of, omega);
    }
}

fn to_mermaid<'a>(
    order: &[&'a str],
    succ: &BTreeMap<&'a str, BTreeSet<&'a str>>,
    status_of: &BTreeMap<&'a str, &'a str>,
    name_of: &BTreeMap<&'a str, &'a str>,
    omega: &str,
) -> String {
    let mut out = String::from("graph TD\n");
    for &id in order {
        let status = status_of.get(id).copied().unwrap_or("unknown");
        let label = label_of(id, name_of);
        // Omega gets a distinct hexagon shape so it reads apart from the rest.
        if id == omega {
            out.push_str(&format!("  {id}{{{{\"{label} · {status}\"}}}}\n"));
        } else {
            out.push_str(&format!("  {id}[\"{label} · {status}\"]\n"));
        }
    }
    for &id in order {
        if let Some(tos) = succ.get(id) {
            for &to in tos {
                out.push_str(&format!("  {id} --> {to}\n"));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::id::HashId;
    use crate::status::Status;
    use serde_json::json;

    fn node(id: &str, status: Status) -> Node {
        Node {
            id: HashId::from_stored(id),
            name: format!("name-{id}"),
            content: json!({"opaque": true}),
            status,
            lease_expires_at: None,
            output: None,
        }
    }

    fn tiny_graph() -> (Graph, Vec<Node>, Vec<Edge>) {
        let graph = Graph {
            id: HashId::from_stored("g1"),
            name: "tiny".to_string(),
            description: String::new(),
            omega: HashId::from_stored("om"),
            sealed: false,
            prototype: false,
        };
        let nodes = vec![node("n1", Status::Open), node("om", Status::Open)];
        let edges = vec![Edge {
            from: HashId::from_stored("n1"),
            to: HashId::from_stored("om"),
        }];
        (graph, nodes, edges)
    }

    #[test]
    fn mermaid_has_header_nodes_and_edge() {
        let (g, nodes, edges) = tiny_graph();
        let out = render(&g, &nodes, &edges, Mode::Mermaid);
        assert!(out.contains("graph TD"));
        assert!(out.contains("n1"));
        assert!(out.contains("om"));
        assert!(out.contains("n1 --> om"));
        // Labels show the node name, not the id.
        assert!(out.contains("n1[\"name-n1 · open\"]"));
        // Omega marked with the distinct hexagon shape, labelled by name.
        assert!(out.contains("om{{\"name-om · open\"}}"));
    }

    #[test]
    fn ascii_is_a_tree_and_marks_omega() {
        let (g, nodes, edges) = tiny_graph();
        let out = render(&g, &nodes, &edges, Mode::Ascii);
        assert!(out.contains("graph (dependency tree)"));
        assert!(out.contains("name-n1 [open]\n"), "root at the margin, labelled by name");
        assert!(out.contains("└─ name-om [open] (omega)"), "omega is the indented child");
        let n1 = out.find("n1").expect("n1 present");
        let om = out.find("om ").expect("om present");
        assert!(n1 < om, "root n1 renders before its child");
    }

    #[test]
    fn render_is_deterministic() {
        let (g, nodes, edges) = tiny_graph();
        let a = render(&g, &nodes, &edges, Mode::Ascii);
        let b = render(&g, &nodes, &edges, Mode::Ascii);
        assert_eq!(a, b);
        let m1 = render(&g, &nodes, &edges, Mode::Mermaid);
        let m2 = render(&g, &nodes, &edges, Mode::Mermaid);
        assert_eq!(m1, m2);
    }

    #[test]
    fn edge_to_unknown_node_is_skipped() {
        let (g, nodes, _) = tiny_graph();
        let edges = vec![Edge {
            from: HashId::from_stored("n1"),
            to: HashId::from_stored("ghost"),
        }];
        let out = render(&g, &nodes, &edges, Mode::Ascii);
        assert!(!out.contains("ghost"));
        // With the only edge dropped, n1 and om are both roots — no connectors.
        assert!(out.contains("name-n1 [open]\n"));
        assert!(!out.contains("└─"));
    }

    #[test]
    fn ascii_tree_deduplicates_shared_nodes() {
        // Diamond a -> {b, c} -> d. d (the omega) is shared by two parents, so it
        // is drawn in full once and back-referenced once.
        let graph = Graph {
            id: HashId::from_stored("g"),
            name: "d".to_string(),
            description: String::new(),
            omega: HashId::from_stored("d"),
            sealed: false,
            prototype: false,
        };
        let nodes = vec![
            node("a", Status::Done),
            node("b", Status::Done),
            node("c", Status::Done),
            node("d", Status::Done),
        ];
        let e = |f: &str, t: &str| Edge {
            from: HashId::from_stored(f),
            to: HashId::from_stored(t),
        };
        let edges = vec![e("a", "b"), e("a", "c"), e("b", "d"), e("c", "d")];
        let out = render(&graph, &nodes, &edges, Mode::Ascii);
        assert_eq!(out.matches("(↑ seen)").count(), 1, "shared node back-referenced once");
        assert!(out.contains("(omega)"));
        assert!(out.contains("├─ ") && out.contains("└─ "), "has branch connectors");
    }

    #[test]
    fn empty_name_falls_back_to_id() {
        // A node with no name yet (the store placeholder) shows its id, not blank.
        let graph = Graph {
            id: HashId::from_stored("g1"),
            name: "tiny".to_string(),
            description: String::new(),
            omega: HashId::from_stored("om"),
            sealed: false,
            prototype: false,
        };
        let mut n1 = node("n1", Status::Open);
        n1.name = String::new();
        let nodes = vec![n1, node("om", Status::Open)];
        let ascii = render(&graph, &nodes, &[], Mode::Ascii);
        assert!(ascii.contains("n1 [open]\n"), "empty name shows the id in ascii");
        let mermaid = render(&graph, &nodes, &[], Mode::Mermaid);
        assert!(mermaid.contains("n1[\"n1 · open\"]"), "empty name shows the id in mermaid");
    }

    #[test]
    fn mode_from_str_round_trips() {
        assert_eq!(Mode::from_str("ascii"), Some(Mode::Ascii));
        assert_eq!(Mode::from_str("mermaid"), Some(Mode::Mermaid));
        assert_eq!(Mode::from_str("bogus"), None);
    }
}
