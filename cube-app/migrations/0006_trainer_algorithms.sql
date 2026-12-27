CREATE TABLE trainer_algorithms (
    id TEXT PRIMARY KEY NOT NULL,
    case_set TEXT NOT NULL,
    case_name TEXT NOT NULL,
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 60),
    notation TEXT NOT NULL CHECK (length(notation) > 0),
    created_at TEXT NOT NULL,
    UNIQUE (case_set, case_name, notation)
);

ALTER TABLE trainer_attempts ADD COLUMN algorithm_id TEXT;
ALTER TABLE trainer_attempts ADD COLUMN algorithm_notation TEXT;
