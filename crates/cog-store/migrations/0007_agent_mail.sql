-- Durable Agent Mail, addresses, references, presence, and delivery state.
-- Edge/log ids are nullable only during this migration; Rust backfill assigns
-- every existing row before the transaction commits, and all new writes provide one.

ALTER TABLE edges ADD COLUMN id TEXT;
CREATE UNIQUE INDEX idx_edges_object_id ON edges(id);

ALTER TABLE log_entries ADD COLUMN id TEXT;
CREATE UNIQUE INDEX idx_log_entries_object_id ON log_entries(id);

CREATE TABLE agent_addresses (
    id             TEXT PRIMARY KEY,
    name           TEXT NOT NULL,
    provider       TEXT NOT NULL CHECK (provider IN ('codex', 'claude')),
    session_id     TEXT NOT NULL,
    cwd            TEXT NOT NULL,
    created_at     INTEGER NOT NULL,
    retired_at     INTEGER,
    retired_reason TEXT,
    UNIQUE(provider, session_id)
);
CREATE INDEX idx_agent_addresses_created ON agent_addresses(created_at, id);

CREATE TABLE address_presence (
    address_id      TEXT PRIMARY KEY REFERENCES agent_addresses(id),
    broker_instance TEXT NOT NULL,
    lease_expires_at INTEGER NOT NULL
);

CREATE TABLE address_delivery (
    address_id       TEXT PRIMARY KEY REFERENCES agent_addresses(id),
    cursor_event_id  INTEGER NOT NULL DEFAULT 0,
    retry_attempt    INTEGER NOT NULL DEFAULT 0,
    retry_at         INTEGER,
    blocked_event_id INTEGER,
    blocked_error    TEXT
);

CREATE TABLE mails (
    id         TEXT PRIMARY KEY,
    name       TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE INDEX idx_mails_created ON mails(created_at, id);

CREATE TABLE mail_participants (
    mail_id    TEXT NOT NULL REFERENCES mails(id),
    address_id TEXT NOT NULL REFERENCES agent_addresses(id),
    ordinal    INTEGER NOT NULL,
    PRIMARY KEY (mail_id, address_id),
    UNIQUE (mail_id, ordinal)
);
CREATE INDEX idx_mail_participants_address ON mail_participants(address_id, mail_id);

CREATE TABLE mail_entries (
    event_id    INTEGER PRIMARY KEY AUTOINCREMENT,
    id          TEXT NOT NULL UNIQUE,
    mail_id     TEXT NOT NULL REFERENCES mails(id),
    from_address TEXT NOT NULL REFERENCES agent_addresses(id),
    at          INTEGER NOT NULL,
    actor       TEXT NOT NULL,
    content     TEXT NOT NULL CHECK (json_valid(content))
);
CREATE INDEX idx_mail_entries_mail ON mail_entries(mail_id, event_id);

CREATE TABLE object_references (
    source_entry_id TEXT NOT NULL REFERENCES mail_entries(id),
    ordinal         INTEGER NOT NULL,
    target_kind     TEXT NOT NULL,
    target_id       TEXT NOT NULL,
    PRIMARY KEY (source_entry_id, ordinal)
);
CREATE INDEX idx_object_references_target ON object_references(target_kind, target_id);
