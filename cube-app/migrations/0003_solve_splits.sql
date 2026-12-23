CREATE TABLE solve_splits (
    solve_id TEXT NOT NULL REFERENCES solves(id) ON DELETE CASCADE,
    split_definition_version INTEGER NOT NULL CHECK (split_definition_version > 0),
    report_json TEXT NOT NULL CHECK (json_valid(report_json)),
    PRIMARY KEY (solve_id, split_definition_version)
);
