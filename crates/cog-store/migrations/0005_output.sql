ALTER TABLE nodes ADD COLUMN output TEXT CHECK (output IS NULL OR json_valid(output));
