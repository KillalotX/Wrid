CREATE TABLE solve_pll_results (
    solve_id TEXT PRIMARY KEY NOT NULL REFERENCES solves(id) ON DELETE CASCADE,
    split_definition_version INTEGER NOT NULL CHECK (split_definition_version > 0),
    case_name TEXT NOT NULL,
    diagram TEXT NOT NULL CHECK (length(diagram) = 13),
    elapsed_ns INTEGER NOT NULL CHECK (elapsed_ns >= 0),
    execution_ns INTEGER NOT NULL CHECK (execution_ns >= 0),
    recognition_ns INTEGER NOT NULL CHECK (recognition_ns >= 0),
    alignment_ns INTEGER NOT NULL CHECK (alignment_ns >= 0),
    CHECK (elapsed_ns = execution_ns + recognition_ns + alignment_ns)
);

CREATE INDEX solve_pll_results_case ON solve_pll_results(case_name);
