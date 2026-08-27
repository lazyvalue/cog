-- Lazy coalescing state and completion-aware provider delivery attempts.

ALTER TABLE address_delivery ADD COLUMN pending_since INTEGER;
ALTER TABLE address_delivery ADD COLUMN pending_observed_event_id INTEGER;
ALTER TABLE address_delivery ADD COLUMN deliver_after INTEGER;
ALTER TABLE address_delivery ADD COLUMN offline_since INTEGER;

CREATE TABLE delivery_attempts (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    address_id       TEXT NOT NULL REFERENCES agent_addresses(id),
    state            TEXT NOT NULL CHECK (state IN ('in_flight', 'completed', 'failed')),
    submitted_at     INTEGER NOT NULL,
    finished_at      INTEGER,
    first_event_id   INTEGER NOT NULL,
    highest_event_id INTEGER NOT NULL,
    entry_count      INTEGER NOT NULL CHECK (entry_count > 0),
    provider_input   TEXT NOT NULL,
    advances         TEXT NOT NULL CHECK (json_valid(advances)),
    error            TEXT,
    CHECK (
        (state = 'in_flight' AND finished_at IS NULL AND error IS NULL)
        OR (state = 'completed' AND finished_at IS NOT NULL AND error IS NULL)
        OR (state = 'failed' AND finished_at IS NOT NULL AND error IS NOT NULL)
    )
);
CREATE UNIQUE INDEX idx_delivery_attempts_one_in_flight
    ON delivery_attempts(address_id) WHERE state = 'in_flight';
CREATE INDEX idx_delivery_attempts_address
    ON delivery_attempts(address_id, id);
