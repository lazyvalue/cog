-- Rename Mailing Lists to Chats without changing durable object or event ids.

ALTER TABLE mailing_lists RENAME TO chats;
ALTER TABLE mailing_list_subscriptions RENAME TO chat_memberships;
ALTER TABLE chat_memberships RENAME COLUMN mailing_list_id TO chat_id;
ALTER TABLE chat_memberships RENAME COLUMN subscribed_at TO joined_at;
ALTER TABLE chat_memberships RENAME COLUMN unsubscribed_at TO left_at;
ALTER TABLE mailing_list_entries RENAME TO chat_entries;
ALTER TABLE chat_entries RENAME COLUMN mailing_list_id TO chat_id;

ALTER TABLE topic_bindings RENAME TO old_topic_bindings;
CREATE TABLE topic_bindings (
    address        TEXT PRIMARY KEY,
    target_kind    TEXT NOT NULL CHECK (target_kind IN ('graph', 'bulletin', 'chat')),
    target_id      TEXT NOT NULL,
    created_at     INTEGER NOT NULL,
    created_actor  TEXT NOT NULL,
    tombstoned_at  INTEGER,
    tombstoned_by  TEXT,
    CHECK ((tombstoned_at IS NULL) = (tombstoned_by IS NULL))
);
INSERT INTO topic_bindings(
    address, target_kind, target_id, created_at, created_actor,
    tombstoned_at, tombstoned_by
)
SELECT address,
       CASE target_kind WHEN 'mailing_list' THEN 'chat' ELSE target_kind END,
       target_id, created_at, created_actor, tombstoned_at, tombstoned_by
FROM old_topic_bindings;
DROP TABLE old_topic_bindings;
CREATE INDEX idx_topic_bindings_live_address
    ON topic_bindings(address) WHERE tombstoned_at IS NULL;
CREATE INDEX idx_topic_bindings_target
    ON topic_bindings(target_kind, target_id, address);

ALTER TABLE object_references RENAME TO old_object_references;
CREATE TABLE object_references (
    source_kind     TEXT NOT NULL CHECK (source_kind IN ('mail', 'chat')),
    source_entry_id TEXT NOT NULL,
    ordinal         INTEGER NOT NULL,
    target_kind     TEXT NOT NULL,
    target_id       TEXT NOT NULL,
    PRIMARY KEY (source_kind, source_entry_id, ordinal)
);
INSERT INTO object_references(
    source_kind, source_entry_id, ordinal, target_kind, target_id
)
SELECT CASE source_kind WHEN 'mailing_list' THEN 'chat' ELSE source_kind END,
       source_entry_id,
       ordinal,
       CASE target_kind
           WHEN 'mailing_list' THEN 'chat'
           WHEN 'mailing_list_entry' THEN 'chat_entry'
           ELSE target_kind
       END,
       target_id
FROM old_object_references;
DROP TABLE old_object_references;
CREATE INDEX idx_object_references_target
    ON object_references(target_kind, target_id);

UPDATE address_delivery
SET blocked_source_kind = 'chat'
WHERE blocked_source_kind = 'mailing_list';
