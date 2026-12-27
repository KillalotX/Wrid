CREATE TABLE trainer_case_progress (
    case_name TEXT PRIMARY KEY NOT NULL,
    known INTEGER NOT NULL CHECK (known IN (0, 1)),
    generation INTEGER NOT NULL CHECK (generation > 0),
    revision TEXT NOT NULL,
    sync_pending INTEGER NOT NULL DEFAULT 1 CHECK (sync_pending IN (0, 1))
);
