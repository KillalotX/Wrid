CREATE TABLE trainer_attempts (
    id TEXT PRIMARY KEY NOT NULL,
    case_set TEXT NOT NULL,
    case_name TEXT NOT NULL,
    mode TEXT NOT NULL CHECK (mode IN ('learn', 'random', 'specific')),
    finished_at TEXT NOT NULL,
    setup TEXT NOT NULL,
    setup_auf INTEGER NOT NULL CHECK (setup_auf BETWEEN 0 AND 3),
    recognition_ns INTEGER CHECK (recognition_ns >= 0),
    execution_ns INTEGER CHECK (execution_ns > 0),
    m_pair_ms INTEGER NOT NULL CHECK (m_pair_ms >= 0),
    move_count INTEGER NOT NULL CHECK (move_count > 0),
    inferred_m_slices INTEGER NOT NULL CHECK (inferred_m_slices BETWEEN 0 AND move_count / 2),
    moves_json TEXT NOT NULL,
    CHECK ((mode = 'learn') = (execution_ns IS NULL)),
    CHECK ((mode = 'random') = (recognition_ns IS NOT NULL))
);

CREATE INDEX trainer_attempts_by_case
    ON trainer_attempts (case_set, case_name, finished_at DESC, id DESC);
