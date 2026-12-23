CREATE TABLE solve_sync_queue (
    solve_id TEXT PRIMARY KEY NOT NULL REFERENCES solves(id) ON DELETE CASCADE,
    status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'synced', 'conflict')),
    attempts INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    last_attempt_at TEXT,
    synced_at TEXT,
    last_error TEXT
);

CREATE INDEX solve_sync_pending ON solve_sync_queue(status, last_attempt_at, solve_id);
