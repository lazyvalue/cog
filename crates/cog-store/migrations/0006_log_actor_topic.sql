-- Promote log actor to a first-class column and add an optional topic (spec-notes).
-- Backfill actor from the actor key existing rows stashed inside data.
ALTER TABLE log_entries ADD COLUMN actor TEXT NOT NULL DEFAULT '';
ALTER TABLE log_entries ADD COLUMN topic TEXT;
UPDATE log_entries SET actor = json_extract(data, '$.actor')
    WHERE json_extract(data, '$.actor') IS NOT NULL;
