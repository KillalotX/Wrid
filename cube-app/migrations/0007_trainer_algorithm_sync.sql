ALTER TABLE trainer_algorithms ADD COLUMN generation INTEGER NOT NULL DEFAULT 1 CHECK (generation > 0);
ALTER TABLE trainer_algorithms ADD COLUMN revision TEXT NOT NULL DEFAULT '';
ALTER TABLE trainer_algorithms ADD COLUMN removed INTEGER NOT NULL DEFAULT 0 CHECK (removed IN (0, 1));
ALTER TABLE trainer_algorithms ADD COLUMN sync_pending INTEGER NOT NULL DEFAULT 1 CHECK (sync_pending IN (0, 1));

UPDATE trainer_algorithms SET revision = id;
