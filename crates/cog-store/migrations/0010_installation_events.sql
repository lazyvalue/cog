-- One durable installation-wide mutation journal for resumable clients.

CREATE TABLE installation_events (
    event_id       INTEGER PRIMARY KEY AUTOINCREMENT,
    at             INTEGER NOT NULL,
    actor          TEXT NOT NULL,
    kind           TEXT NOT NULL,
    entity_kind    TEXT NOT NULL,
    entity_id      TEXT NOT NULL,
    graph_id       TEXT,
    address_id     TEXT,
    topic_addresses TEXT NOT NULL CHECK (json_valid(topic_addresses)),
    data           TEXT NOT NULL CHECK (json_valid(data))
);
CREATE INDEX idx_installation_events_kind
    ON installation_events(kind, event_id);
CREATE INDEX idx_installation_events_entity
    ON installation_events(entity_kind, entity_id, event_id);
CREATE INDEX idx_installation_events_graph
    ON installation_events(graph_id, event_id) WHERE graph_id IS NOT NULL;
CREATE INDEX idx_installation_events_address
    ON installation_events(address_id, event_id) WHERE address_id IS NOT NULL;
