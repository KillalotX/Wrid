CREATE TABLE solve_oll_results (
    solve_id TEXT PRIMARY KEY NOT NULL REFERENCES solves(id) ON DELETE CASCADE,
    split_definition_version INTEGER NOT NULL CHECK (split_definition_version > 0),
    case_number INTEGER NOT NULL CHECK (case_number BETWEEN 0 AND 57),
    diagram TEXT NOT NULL CHECK (length(diagram) = 26),
    elapsed_ns INTEGER NOT NULL CHECK (elapsed_ns >= 0),
    execution_ns INTEGER NOT NULL CHECK (execution_ns >= 0),
    recognition_ns INTEGER NOT NULL CHECK (recognition_ns >= 0),
    CHECK (elapsed_ns = execution_ns + recognition_ns)
);
