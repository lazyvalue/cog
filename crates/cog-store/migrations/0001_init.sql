-- Base-fact tables and derivation views for the graph substrate.
-- See docs/specs/spec-storage.md. Derivation is views only (ADR-0005).

CREATE TABLE graphs (
    id            TEXT PRIMARY KEY,
    name          TEXT NOT NULL,
    description   TEXT NOT NULL,
    omega_node_id TEXT NOT NULL,
    sealed        INTEGER NOT NULL DEFAULT 0,
    created_at    INTEGER NOT NULL
);

-- The fixed status -> type map. Seeded from cog_core::Status::ALL on open, so the
-- enum is the single source; this table materializes it for SQL joins.
CREATE TABLE statuses (
    name TEXT PRIMARY KEY,
    type TEXT NOT NULL
);

CREATE TABLE nodes (
    id         TEXT PRIMARY KEY,
    graph_id   TEXT NOT NULL REFERENCES graphs(id),
    content    TEXT NOT NULL CHECK (json_valid(content)),
    status     TEXT NOT NULL REFERENCES statuses(name),
    tombstoned INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL
);
CREATE INDEX idx_nodes_graph ON nodes(graph_id);

CREATE TABLE edges (
    graph_id   TEXT NOT NULL REFERENCES graphs(id),
    from_id    TEXT NOT NULL REFERENCES nodes(id),
    to_id      TEXT NOT NULL REFERENCES nodes(id),
    tombstoned INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (graph_id, from_id, to_id)
);
-- Reverse lookup: predecessors of a node.
CREATE INDEX idx_edges_to ON edges(graph_id, to_id);

CREATE TABLE log_entries (
    owner_kind TEXT NOT NULL,
    owner_id   TEXT NOT NULL,
    seq        INTEGER NOT NULL,
    at         INTEGER NOT NULL,
    kind       TEXT NOT NULL,
    data       TEXT NOT NULL CHECK (json_valid(data)),
    PRIMARY KEY (owner_kind, owner_id, seq)
);

-- Derivation views (recursive CTEs over the base tables; tombstoned rows
-- excluded). Each is global, filtered by graph_id by the caller.

-- Nodes with a directed path to their graph's omega node. Seeded at omega and
-- walked backward over non-tombstoned edges through non-tombstoned nodes.
CREATE VIEW omega_reaching AS
WITH RECURSIVE reach(graph_id, node_id) AS (
    SELECT g.id, g.omega_node_id FROM graphs g
    UNION
    SELECT e.graph_id, e.from_id
    FROM edges e
    JOIN reach r ON e.graph_id = r.graph_id AND e.to_id = r.node_id
    JOIN nodes fn ON fn.id = e.from_id
    WHERE e.tombstoned = 0 AND fn.tombstoned = 0
)
SELECT graph_id, node_id FROM reach;

-- Non-tombstoned nodes with no path to omega.
CREATE VIEW island_nodes AS
SELECT n.graph_id AS graph_id, n.id AS node_id
FROM nodes n
WHERE n.tombstoned = 0
  AND NOT EXISTS (
      SELECT 1 FROM omega_reaching o
      WHERE o.graph_id = n.graph_id AND o.node_id = n.id
  );

-- Claimable nodes: open-type, not tombstoned, can reach omega, every
-- non-tombstoned predecessor is closed-type.
CREATE VIEW ready_nodes AS
SELECT n.graph_id AS graph_id, n.id AS node_id
FROM nodes n
JOIN statuses s ON s.name = n.status
JOIN omega_reaching o ON o.graph_id = n.graph_id AND o.node_id = n.id
WHERE n.tombstoned = 0
  AND s.type = 'open'
  AND NOT EXISTS (
      SELECT 1 FROM edges e
      JOIN nodes p ON p.id = e.from_id
      JOIN statuses ps ON ps.name = p.status
      WHERE e.graph_id = n.graph_id AND e.to_id = n.id
        AND e.tombstoned = 0 AND p.tombstoned = 0
        AND ps.type <> 'closed'
  );

-- Primary derived graph status.
CREATE VIEW graph_primary_status AS
SELECT g.id AS graph_id,
  CASE
    WHEN os.type = 'closed' THEN 'complete'
    WHEN EXISTS (SELECT 1 FROM ready_nodes r WHERE r.graph_id = g.id) THEN 'open'
    ELSE 'ready_set_zero'
  END AS status
FROM graphs g
JOIN nodes o ON o.id = g.omega_node_id
JOIN statuses os ON os.name = o.status;

-- Orthogonal islands indicator.
CREATE VIEW graph_islands AS
SELECT g.id AS graph_id,
  CASE
    WHEN NOT EXISTS (SELECT 1 FROM island_nodes i WHERE i.graph_id = g.id) THEN 'none'
    WHEN EXISTS (
        SELECT 1 FROM island_nodes i
        JOIN nodes n ON n.id = i.node_id
        JOIN statuses s ON s.name = n.status
        WHERE i.graph_id = g.id AND s.type <> 'closed'
    ) THEN 'incomplete'
    ELSE 'complete'
  END AS islands
FROM graphs g;
