# The graph log is one deviation timeline

The graph's append-only log records both structural mutations (add/remove node,
add/remove edge, edit content) and node status transitions, so the whole story of
how execution deviated from the plan reads in one place. Node logs still hold
finer per-node detail.

## Consequences

Status transitions appear in both the node log and the graph log. This
duplication is deliberate — the single-timeline read is the point of the feature,
and a consumer wanting one node's detail reads its node log instead.
