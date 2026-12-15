CREATE TABLE sessions (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL CHECK (length(trim(name)) > 0),
    settings_json TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(settings_json)),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

INSERT INTO sessions (id, name, created_at, updated_at)
VALUES ('00000000-0000-4000-8000-000000000001', 'Main',
        strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), strftime('%Y-%m-%dT%H:%M:%fZ', 'now'));

CREATE TABLE cubes (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    model TEXT,
    bluetooth_address TEXT UNIQUE,
    hardware_version TEXT,
    firmware_version TEXT,
    protocol_version TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE cube_streams (
    id TEXT PRIMARY KEY NOT NULL,
    cube_id TEXT NOT NULL REFERENCES cubes(id),
    started_at TEXT NOT NULL,
    ended_at TEXT,
    end_reason TEXT
);

CREATE TABLE solves (
    id TEXT PRIMARY KEY NOT NULL,
    session_id TEXT NOT NULL REFERENCES sessions(id),
    cube_id TEXT REFERENCES cubes(id),
    created_at TEXT NOT NULL,
    duration_ns INTEGER NOT NULL CHECK (duration_ns > 0),
    inspection_ns INTEGER CHECK (inspection_ns >= 0),
    scramble TEXT,
    penalty TEXT NOT NULL DEFAULT 'none' CHECK (penalty IN ('none', '+2', 'dnf')),
    timing_source TEXT NOT NULL CHECK (timing_source IN ('manual', 'smart_cube')),
    comment TEXT,
    updated_at TEXT NOT NULL,
    deleted_at TEXT,
    revision INTEGER NOT NULL DEFAULT 1 CHECK (revision > 0),
    initial_facelets TEXT CHECK (length(initial_facelets) = 54),
    final_facelets TEXT CHECK (length(final_facelets) = 54),
    telemetry_complete INTEGER CHECK (telemetry_complete IN (0, 1)),
    missing_move_count INTEGER CHECK (missing_move_count >= 0),
    cube_stream_id TEXT REFERENCES cube_streams(id),
    protocol_version TEXT
);

CREATE INDEX solves_session_recent ON solves(session_id, created_at DESC, id DESC);

CREATE TABLE cube_packets (
    id INTEGER PRIMARY KEY,
    stream_id TEXT NOT NULL REFERENCES cube_streams(id),
    received_at TEXT NOT NULL,
    host_monotonic_ns INTEGER NOT NULL CHECK (host_monotonic_ns >= 0),
    characteristic_uuid TEXT NOT NULL,
    raw_bytes BLOB NOT NULL,
    decrypted_bytes BLOB,
    opcode INTEGER CHECK (opcode BETWEEN 0 AND 255),
    decoded_json TEXT CHECK (decoded_json IS NULL OR json_valid(decoded_json))
);

CREATE INDEX cube_packets_stream ON cube_packets(stream_id, id);

CREATE TABLE solve_moves (
    solve_id TEXT NOT NULL REFERENCES solves(id) ON DELETE CASCADE,
    move_index INTEGER NOT NULL CHECK (move_index >= 0),
    notation TEXT,
    move_counter INTEGER CHECK (move_counter BETWEEN 0 AND 255),
    cube_interval_ms INTEGER CHECK (cube_interval_ms >= 0),
    cube_time_ns INTEGER CHECK (cube_time_ns >= 0),
    host_monotonic_ns INTEGER CHECK (host_monotonic_ns >= 0),
    received_at TEXT,
    packet_id INTEGER REFERENCES cube_packets(id),
    recovered INTEGER CHECK (recovered IN (0, 1)),
    facelets_after TEXT CHECK (length(facelets_after) = 54),
    PRIMARY KEY (solve_id, move_index)
);
