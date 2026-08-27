-- Hierarchical Topic bindings and durable Mailing Lists.

CREATE TABLE topic_bindings (
    address        TEXT PRIMARY KEY,
    target_kind    TEXT NOT NULL CHECK (target_kind IN ('graph', 'bulletin', 'mailing_list')),
    target_id      TEXT NOT NULL,
    created_at     INTEGER NOT NULL,
    created_actor  TEXT NOT NULL,
    tombstoned_at  INTEGER,
    tombstoned_by  TEXT,
    CHECK ((tombstoned_at IS NULL) = (tombstoned_by IS NULL))
);
CREATE INDEX idx_topic_bindings_live_address
    ON topic_bindings(address) WHERE tombstoned_at IS NULL;
CREATE INDEX idx_topic_bindings_target
    ON topic_bindings(target_kind, target_id, address);

CREATE TABLE mailing_lists (
    id              TEXT PRIMARY KEY,
    name            TEXT NOT NULL,
    creator_address TEXT NOT NULL REFERENCES agent_addresses(id),
    created_at      INTEGER NOT NULL,
    created_actor   TEXT NOT NULL
);
CREATE INDEX idx_mailing_lists_created ON mailing_lists(created_at, id);

CREATE TABLE mailing_list_subscriptions (
    mailing_list_id TEXT NOT NULL REFERENCES mailing_lists(id),
    address_id      TEXT NOT NULL REFERENCES agent_addresses(id),
    subscribed_at   INTEGER NOT NULL,
    unsubscribed_at INTEGER,
    cursor_event_id INTEGER NOT NULL,
    PRIMARY KEY (mailing_list_id, address_id)
);
CREATE INDEX idx_mailing_list_subscriptions_address
    ON mailing_list_subscriptions(address_id, mailing_list_id);

CREATE TABLE mailing_list_entries (
    id               TEXT PRIMARY KEY,
    event_id         INTEGER NOT NULL UNIQUE,
    mailing_list_id  TEXT NOT NULL REFERENCES mailing_lists(id),
    from_address     TEXT NOT NULL REFERENCES agent_addresses(id),
    at               INTEGER NOT NULL,
    actor            TEXT NOT NULL,
    content          TEXT NOT NULL CHECK (json_valid(content))
);
CREATE INDEX idx_mailing_list_entries_list
    ON mailing_list_entries(mailing_list_id, event_id);

ALTER TABLE address_delivery ADD COLUMN blocked_source_kind TEXT;
ALTER TABLE address_delivery ADD COLUMN blocked_source_id TEXT;

ALTER TABLE object_references RENAME TO old_object_references;
CREATE TABLE object_references (
    source_kind     TEXT NOT NULL CHECK (source_kind IN ('mail', 'mailing_list')),
    source_entry_id TEXT NOT NULL,
    ordinal         INTEGER NOT NULL,
    target_kind     TEXT NOT NULL,
    target_id       TEXT NOT NULL,
    PRIMARY KEY (source_kind, source_entry_id, ordinal)
);
INSERT INTO object_references(source_kind, source_entry_id, ordinal, target_kind, target_id)
SELECT 'mail', source_entry_id, ordinal, target_kind, target_id
FROM old_object_references;
DROP TABLE old_object_references;
CREATE INDEX idx_object_references_target
    ON object_references(target_kind, target_id);
