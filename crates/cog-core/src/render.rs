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
    let omega = graph.omega.as_str();

    match mode {
        Mode::Ascii => to_ascii(&order, &succ, &status_of, omega),
        Mode::Mermaid => to_mermaid(&order, &succ, &status_of, omega),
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

fn to_ascii(
    order: &[&str],
    succ: &BTreeMap<&str, BTreeSet<&str>>,
    status_of: &BTreeMap<&str, &str>,
    omega: &str,
) -> String {
    let mut out = String::from("graph (topological order)\n");
    for &id in order {
        let status = status_of.get(id).copied().unwrap_or("unknown");
        let marker = if id == omega { " (omega)" } else { "" };
        let succs: Vec<&str> =
            succ.get(id).map(|s| s.iter().copied().collect()).unwrap_or_default();
        let tail = if succs.is_empty() {
            "(none)".to_string()
        } else {
            succs.join(", ")
        };
        out.push_str(&format!("{id} [{status}]{marker} -> {tail}\n"));
    }
    out
}

fn to_mermaid(
    order: &[&str],
    succ: &BTreeMap<&str, BTreeSet<&str>>,
    status_of: &BTreeMap<&str, &str>,
    omega: &str,
) -> String {
    let mut out = String::from("graph TD\n");
    for &id in order {
        let status = status_of.get(id).copied().unwrap_or("unknown");
        // Omega gets a distinct hexagon shape so it reads apart from the rest.
        if id == omega {
            out.push_str(&format!("  {id}{{{{\"{id} · {status}\"}}}}\n"));
        } else {
            out.push_str(&format!("  {id}[\"{id} · {status}\"]\n"));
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
            content: json!({"opaque": true}),
            status,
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
        // Omega marked with the distinct hexagon shape.
        assert!(out.contains("om{{"));
    }

    #[test]
    fn ascii_is_topological_and_marks_omega() {
        let (g, nodes, edges) = tiny_graph();
        let out = render(&g, &nodes, &edges, Mode::Ascii);
        let n1 = out.find("n1").expect("n1 present");
        let om = out.find("om ").expect("om line present");
        assert!(n1 < om, "root n1 must render before omega");
        assert!(out.contains("(omega)"));
        assert!(out.contains("-> (none)"), "omega has no successors");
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
        assert!(out.contains("n1 [open] -> (none)"));
    }

    #[test]
    fn mode_from_str_round_trips() {
        assert_eq!(Mode::from_str("ascii"), Some(Mode::Ascii));
        assert_eq!(Mode::from_str("mermaid"), Some(Mode::Mermaid));
        assert_eq!(Mode::from_str("bogus"), None);
    }
}
