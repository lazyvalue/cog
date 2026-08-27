//! Pure graph rendering.
//!
//! Formats a graph's nodes, edges, and node statuses as text in one of three
//! modes: `ascii` (a dependency tree), `mermaid` (a flowchart), and `frontiers`
//! (parallel waves).
//! Per spec-render, it stores nothing and derives nothing — it is formatting
//! over base facts. Graph and node labels use their human-readable names, with id
//! fallback for an empty legacy name; `content` is opaque (spec-graph) and is
//! never read. The caller passes only non-tombstoned nodes and edges; this module
//! does not filter.

use std::collections::{BTreeMap, BTreeSet};

use crate::model::{Edge, Graph, Node};

/// Which text form to render.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Ascii,
    Mermaid,
    Frontiers,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Ascii => "ascii",
            Mode::Mermaid => "mermaid",
            Mode::Frontiers => "frontiers",
        }
    }

    /// Parse a mode from its request string.
    pub fn parse(s: &str) -> Option<Mode> {
        match s {
            "ascii" => Some(Mode::Ascii),
            "mermaid" => Some(Mode::Mermaid),
            "frontiers" => Some(Mode::Frontiers),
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
    let status_of: BTreeMap<&str, &str> = nodes
        .iter()
        .map(|n| (n.id.as_str(), n.status.as_str()))
        .collect();
    let name_of: BTreeMap<&str, &str> = nodes
        .iter()
        .map(|n| (n.id.as_str(), n.name.as_str()))
        .collect();
    let omega = graph.omega.as_str();
    let graph_label = if graph.name.is_empty() {
        graph.id.as_str()
    } else {
        graph.name.as_str()
    };

    // The frontier of a node is its longest dependency chain from a root — the
    // parallel wave it belongs to. Both the ascii tags and the frontiers view use it.
    let frontier = frontiers(&order, &succ, &status_of);

    match mode {
        Mode::Ascii => to_ascii(
            &order,
            &succ,
            &status_of,
            &name_of,
            &frontier,
            omega,
            graph_label,
        ),
        Mode::Mermaid => to_mermaid(&order, &succ, &status_of, &name_of, omega, graph_label),
        Mode::Frontiers => to_frontiers(&status_of, &name_of, &frontier, omega, graph_label),
    }
}

/// Each node's **frontier** — the length of its longest dependency chain from a
/// root, i.e. the parallel wave it can first run in. Roots are frontier 0; a node
/// is one past its deepest predecessor. Relaxed along the topological order.
fn frontiers<'a>(
    order: &[&'a str],
    succ: &BTreeMap<&'a str, BTreeSet<&'a str>>,
    status_of: &BTreeMap<&'a str, &'a str>,
) -> BTreeMap<&'a str, usize> {
    let mut depth: BTreeMap<&str, usize> = status_of.keys().map(|&id| (id, 0usize)).collect();
    for &u in order {
        let du = depth[u];
        if let Some(vs) = succ.get(u) {
            for &v in vs {
                let d = depth.get_mut(v).expect("successor is a known node");
                *d = (*d).max(du + 1);
            }
        }
    }
    depth
}

/// The frontiers view: one row per wave, listing the nodes that can run once the
/// rows above have closed. This is the parallelizable frontier made explicit — it
/// is a planning layering (longest-path depth), not the runtime schedule, since a
/// node is claimable the moment its own predecessors close.
fn to_frontiers<'a>(
    status_of: &BTreeMap<&'a str, &'a str>,
    name_of: &BTreeMap<&'a str, &'a str>,
    frontier: &BTreeMap<&'a str, usize>,
    omega: &str,
    graph_label: &str,
) -> String {
    let max = frontier.values().copied().max().unwrap_or(0);
    // status_of is a BTreeMap, so ids are already in a stable (id) order per wave.
    let mut out = format!("graph {graph_label} (frontiers)\n");
    for level in 0..=max {
        let row: Vec<String> = status_of
            .keys()
            .filter(|&&id| frontier[id] == level)
            .map(|&id| {
                let status = status_of.get(id).copied().unwrap_or("unknown");
                let omark = if id == omega { " (omega)" } else { "" };
                format!("{} [{status}]{omark}", label_of(id, name_of))
            })
            .collect();
        if !row.is_empty() {
            out.push_str(&format!("frontier {level}: {}\n", row.join(", ")));
        }
    }
    out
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
fn topo_order<'a>(nodes: &'a [Node], succ: &BTreeMap<&'a str, BTreeSet<&'a str>>) -> Vec<&'a str> {
    let mut indegree: BTreeMap<&str, usize> = nodes.iter().map(|n| (n.id.as_str(), 0)).collect();
    for tos in succ.values() {
        for &to in tos {
            *indegree.entry(to).or_default() += 1;
        }
    }

    // BTreeSet keeps the ready frontier ordered by id for stable tie-breaking.
    let mut ready: BTreeSet<&str> = indegree
        .iter()
        .filter(|&(_, &d)| d == 0)
        .map(|(&id, _)| id)
        .collect();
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

/// A dependency tree drawn top-left to bottom-right: roots at the margin, each node
/// indented under a parent with `├─`/`└─`/`│` connectors, and the omega node as the
/// last and deepest line. To achieve that, a node reached by more than one parent is
/// drawn in full under its *deepest* parent (the one on the longest path from a
/// root), and siblings are ordered deepest-last — so the descent toward omega is
/// always the final branch. The node's other, shallower parents show a reference
/// line (`↑ seen` when the full draw is above, `↓ below`/`↓ omega` when it is below),
/// so every edge is still represented without redrawing subtrees. Roots are ordered
/// so the omega-bearing one comes last; islands and cycle remnants (which never
/// reach omega) are drawn first, so nothing is lost.
fn to_ascii<'a>(
    order: &[&'a str],
    succ: &BTreeMap<&'a str, BTreeSet<&'a str>>,
    status_of: &BTreeMap<&'a str, &'a str>,
    name_of: &BTreeMap<&'a str, &'a str>,
    frontier: &BTreeMap<&'a str, usize>,
    omega: &str,
    graph_label: &str,
) -> String {
    // Topological position, for acyclic draw-parent choice and depth comparison.
    let topo_index: BTreeMap<&str, usize> =
        order.iter().enumerate().map(|(i, &id)| (id, i)).collect();

    // A node's frontier doubles as its longest-path depth for placement.
    let depth = frontier;

    // Predecessors, to pick each node's draw-parent.
    let mut preds: BTreeMap<&str, Vec<&str>> =
        status_of.keys().map(|&id| (id, Vec::new())).collect();
    for (&p, vs) in succ {
        for &v in vs {
            preds
                .get_mut(v)
                .expect("edge endpoint is a known node")
                .push(p);
        }
    }

    // Draw-parent = the predecessor earlier in topo order with the greatest
    // (depth, id) — the deepest, latest-drawn parent, so the full draw sinks toward
    // the bottom-right. A node with no earlier predecessor (a root, island, or cycle
    // remnant) has none and is drawn at the margin.
    let mut draw_parent: BTreeMap<&str, Option<&str>> = BTreeMap::new();
    let mut tree_children: BTreeMap<&str, Vec<&str>> =
        status_of.keys().map(|&id| (id, Vec::new())).collect();
    let mut roots: Vec<&str> = Vec::new();
    for &c in status_of.keys() {
        let ci = topo_index[c];
        let chosen = preds[c]
            .iter()
            .copied()
            .filter(|&p| topo_index[p] < ci)
            .max_by(|&a, &b| depth[a].cmp(&depth[b]).then(a.cmp(b)));
        draw_parent.insert(c, chosen);
        match chosen {
            Some(p) => tree_children
                .get_mut(p)
                .expect("parent is a known node")
                .push(c),
            None => roots.push(c),
        }
    }

    // The greatest depth in each node's tree-subtree, computed children-first over
    // the reverse topological order. This — not a node's own depth — is what orders
    // the descent to omega last: two equal-depth branches are ranked by how deep
    // their subtrees ultimately sink.
    let mut sub_depth: BTreeMap<&str, usize> = depth.clone();
    for &id in order.iter().rev() {
        if let Some(&p) = draw_parent.get(id).and_then(|o| o.as_ref()) {
            let s = sub_depth[id];
            let d = sub_depth.get_mut(p).expect("parent is a known node");
            *d = (*d).max(s);
        }
    }

    // Roots ordered so the deepest subtree (the one sinking to omega) is drawn last.
    roots.sort_by(|&a, &b| sub_depth[a].cmp(&sub_depth[b]).then(a.cmp(b)));

    let mut out = format!("graph {graph_label} (dependency tree)\n");
    let mut drawn: BTreeSet<&str> = BTreeSet::new();
    for &root in &roots {
        walk_tree(
            root,
            "",
            true,
            true,
            &mut out,
            &mut drawn,
            succ,
            &draw_parent,
            &sub_depth,
            frontier,
            status_of,
            name_of,
            omega,
        );
    }
    // Safety net: anything a cycle left undrawn is emitted as its own root.
    for &id in status_of.keys() {
        if !drawn.contains(id) {
            walk_tree(
                id,
                "",
                true,
                true,
                &mut out,
                &mut drawn,
                succ,
                &draw_parent,
                &sub_depth,
                frontier,
                status_of,
                name_of,
                omega,
            );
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
    drawn: &mut BTreeSet<&'a str>,
    succ: &BTreeMap<&'a str, BTreeSet<&'a str>>,
    draw_parent: &BTreeMap<&'a str, Option<&'a str>>,
    sub_depth: &BTreeMap<&'a str, usize>,
    frontier: &BTreeMap<&'a str, usize>,
    status_of: &BTreeMap<&'a str, &'a str>,
    name_of: &BTreeMap<&'a str, &'a str>,
    omega: &str,
) {
    let status = status_of.get(id).copied().unwrap_or("unknown");
    let fr = frontier.get(id).copied().unwrap_or(0);
    // Each node carries its frontier (parallel wave); omega is also marked.
    let tag = if id == omega {
        format!(" (f{fr}, omega)")
    } else {
        format!(" (f{fr})")
    };
    let label = format!("{} [{status}]{tag}", label_of(id, name_of));

    if is_root {
        out.push_str(&label);
        out.push('\n');
    } else {
        out.push_str(prefix);
        out.push_str(if is_last { "└─ " } else { "├─ " });
        out.push_str(&label);
        out.push('\n');
    }
    drawn.insert(id);

    // Successors ordered deepest-last, so the branch descending toward omega is the
    // final one drawn.
    let mut kids: Vec<&str> = succ
        .get(id)
        .map(|s| s.iter().copied().collect())
        .unwrap_or_default();
    kids.sort_by(|&a, &b| sub_depth[a].cmp(&sub_depth[b]).then(a.cmp(b)));

    let child_prefix = if is_root {
        String::new()
    } else {
        format!("{prefix}{}", if is_last { "   " } else { "│  " })
    };
    let n = kids.len();
    for (i, &c) in kids.iter().enumerate() {
        let last = i + 1 == n;
        // A child is drawn in full here only if this node is its chosen draw-parent
        // and it is not already drawn; otherwise it is a reference to its full draw.
        let is_tree = draw_parent.get(c).copied().flatten() == Some(id) && !drawn.contains(c);
        if is_tree {
            walk_tree(
                c,
                &child_prefix,
                last,
                false,
                out,
                drawn,
                succ,
                draw_parent,
                sub_depth,
                frontier,
                status_of,
                name_of,
                omega,
            );
        } else {
            // A reference to c's full draw elsewhere: the arrow gives the direction
            // (↑ already shown above, ↓ shown below) and the frontier locates it.
            let cstatus = status_of.get(c).copied().unwrap_or("unknown");
            let arrow = if drawn.contains(c) { "↑" } else { "↓" };
            let frc = frontier.get(c).copied().unwrap_or(0);
            out.push_str(&child_prefix);
            out.push_str(if last { "└─ " } else { "├─ " });
            out.push_str(&format!(
                "{} [{cstatus}] ({arrow} f{frc})\n",
                label_of(c, name_of)
            ));
        }
    }
}

fn to_mermaid<'a>(
    order: &[&'a str],
    succ: &BTreeMap<&'a str, BTreeSet<&'a str>>,
    status_of: &BTreeMap<&'a str, &'a str>,
    name_of: &BTreeMap<&'a str, &'a str>,
    omega: &str,
    graph_label: &str,
) -> String {
    let mut out = String::from("graph TD\n");
    out.push_str(&format!("  subgraph cog_graph[\"{graph_label}\"]\n"));
    for &id in order {
        let status = status_of.get(id).copied().unwrap_or("unknown");
        let label = label_of(id, name_of);
        // Omega gets a distinct hexagon shape so it reads apart from the rest.
        if id == omega {
            out.push_str(&format!("    {id}{{{{\"{label} · {status}\"}}}}\n"));
        } else {
            out.push_str(&format!("    {id}[\"{label} · {status}\"]\n"));
        }
    }
    for &id in order {
        if let Some(tos) = succ.get(id) {
            for &to in tos {
                out.push_str(&format!("    {id} --> {to}\n"));
            }
        }
    }
    out.push_str("  end\n");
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
            id: HashId::from_stored("e1"),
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
        assert!(
            out.contains("subgraph cog_graph[\"tiny\"]"),
            "the graph's human-readable name titles the Mermaid container: {out}"
        );
        assert!(out.trim_end().ends_with("end"));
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
        assert!(out.starts_with("graph tiny (dependency tree)\n"));
        // Root at the margin, tagged with its frontier (f0).
        assert!(
            out.contains("name-n1 [open] (f0)\n"),
            "root at the margin, labelled by name"
        );
        // Omega is the indented child at frontier 1, marked omega.
        assert!(
            out.contains("└─ name-om [open] (f1, omega)"),
            "omega is the indented child"
        );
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
            id: HashId::from_stored("e1"),
            from: HashId::from_stored("n1"),
            to: HashId::from_stored("ghost"),
        }];
        let out = render(&g, &nodes, &edges, Mode::Ascii);
        assert!(!out.contains("ghost"));
        // With the only edge dropped, n1 and om are both roots — no connectors.
        assert!(out.contains("name-n1 [open] (f0)\n"));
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
            id: HashId::from_stored(format!("e-{f}-{t}")),
            from: HashId::from_stored(f),
            to: HashId::from_stored(t),
        };
        let edges = vec![e("a", "b"), e("a", "c"), e("b", "d"), e("c", "d")];
        let out = render(&graph, &nodes, &edges, Mode::Ascii);
        // d (omega, frontier 2) is drawn in full under one parent and referenced from
        // the other, so exactly one downward reference appears; the full draw is omega.
        assert_eq!(
            out.matches("(↓ f2)").count(),
            1,
            "shared omega referenced once, downward"
        );
        assert_eq!(
            out.matches(", omega)").count(),
            1,
            "omega drawn in full once"
        );
        assert!(
            out.contains("├─ ") && out.contains("└─ "),
            "has branch connectors"
        );
        // The full omega draw is the last line — bottom of the layout.
        let last = out.trim_end().lines().last().unwrap();
        assert!(
            last.contains("omega)") && !last.contains('↓'),
            "omega is the last line"
        );
    }

    #[test]
    fn ascii_puts_omega_last_and_deepest() {
        // Two paths of unequal length converge on omega:
        //   r -> short -> om   and   r -> a -> b -> om
        // The omega draw must sink to the bottom-right: the last line, most indented.
        let graph = Graph {
            id: HashId::from_stored("g"),
            name: "converge".to_string(),
            description: String::new(),
            omega: HashId::from_stored("om"),
            sealed: false,
            prototype: false,
        };
        let nodes = vec![
            node("r", Status::Done),
            node("short", Status::Done),
            node("a", Status::Done),
            node("b", Status::Done),
            node("om", Status::Open),
        ];
        let e = |f: &str, t: &str| Edge {
            id: HashId::from_stored(format!("e-{f}-{t}")),
            from: HashId::from_stored(f),
            to: HashId::from_stored(t),
        };
        let edges = vec![
            e("r", "short"),
            e("r", "a"),
            e("a", "b"),
            e("short", "om"),
            e("b", "om"),
        ];
        let out = render(&graph, &nodes, &edges, Mode::Ascii);

        let lines: Vec<&str> = out.trim_end().lines().collect();
        let last = *lines.last().unwrap();
        // Omega is the final line, drawn in full (not a reference).
        assert!(
            last.contains("omega)") && !last.contains('↓'),
            "omega is the last line: {out}"
        );
        // And the most-indented: its leading whitespace is the longest.
        let indent = |l: &str| l.len() - l.trim_start().len();
        let max_indent = lines.iter().map(|l| indent(l)).max().unwrap();
        assert_eq!(indent(last), max_indent, "omega is the deepest line: {out}");
        // The shallower path references omega (frontier 3) downward exactly once.
        assert_eq!(
            out.matches("(↓ f3)").count(),
            1,
            "short path points down to omega: {out}"
        );
    }

    #[test]
    fn empty_name_falls_back_to_id() {
        // A graph or node with an empty legacy name shows its id, not a blank.
        let graph = Graph {
            id: HashId::from_stored("g1"),
            name: String::new(),
            description: String::new(),
            omega: HashId::from_stored("om"),
            sealed: false,
            prototype: false,
        };
        let mut n1 = node("n1", Status::Open);
        n1.name = String::new();
        let nodes = vec![n1, node("om", Status::Open)];
        let ascii = render(&graph, &nodes, &[], Mode::Ascii);
        assert!(ascii.starts_with("graph g1 (dependency tree)\n"));
        assert!(
            ascii.contains("n1 [open] (f0)\n"),
            "empty name shows the id in ascii"
        );
        let mermaid = render(&graph, &nodes, &[], Mode::Mermaid);
        assert!(mermaid.contains("subgraph cog_graph[\"g1\"]"));
        assert!(
            mermaid.contains("n1[\"n1 · open\"]"),
            "empty name shows the id in mermaid"
        );
    }

    #[test]
    fn mode_from_str_round_trips() {
        assert_eq!(Mode::parse("ascii"), Some(Mode::Ascii));
        assert_eq!(Mode::parse("mermaid"), Some(Mode::Mermaid));
        assert_eq!(Mode::parse("frontiers"), Some(Mode::Frontiers));
        assert_eq!(Mode::parse("bogus"), None);
    }

    #[test]
    fn frontiers_group_nodes_by_wave() {
        // r -> {a, b}; a -> om; b -> om. a and b share frontier 1; om is frontier 2.
        let graph = Graph {
            id: HashId::from_stored("g"),
            name: "waves".to_string(),
            description: String::new(),
            omega: HashId::from_stored("om"),
            sealed: false,
            prototype: false,
        };
        let nodes = vec![
            node("r", Status::Done),
            node("a", Status::Done),
            node("b", Status::Open),
            node("om", Status::Open),
        ];
        let e = |f: &str, t: &str| Edge {
            id: HashId::from_stored(format!("e-{f}-{t}")),
            from: HashId::from_stored(f),
            to: HashId::from_stored(t),
        };
        let edges = vec![e("r", "a"), e("r", "b"), e("a", "om"), e("b", "om")];
        let out = render(&graph, &nodes, &edges, Mode::Frontiers);

        assert!(out.starts_with("graph waves (frontiers)\n"));
        assert!(
            out.contains("frontier 0: name-r [done]\n"),
            "root wave: {out}"
        );
        // a and b are the same wave, listed together in id order.
        assert!(
            out.contains("frontier 1: name-a [done], name-b [open]\n"),
            "shared wave: {out}"
        );
        // omega is its own final wave, marked.
        assert!(
            out.contains("frontier 2: name-om [open] (omega)\n"),
            "omega wave: {out}"
        );
        // Waves ascend and omega is the last line.
        let last = out.trim_end().lines().last().unwrap();
        assert!(last.starts_with("frontier 2:") && last.contains("(omega)"));
    }
}
