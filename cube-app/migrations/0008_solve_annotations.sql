ALTER TABLE solves ADD COLUMN is_favorite INTEGER NOT NULL DEFAULT 0 CHECK (is_favorite IN (0, 1));
ALTER TABLE solves ADD COLUMN annotation_updated_at TEXT;
