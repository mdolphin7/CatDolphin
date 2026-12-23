CREATE TABLE runs (
    id INTEGER PRIMARY KEY,
    label TEXT NOT NULL,
    parent INTEGER REFERENCES runs(id),
    state TEXT NOT NULL DEFAULT 'running' CHECK(state IN ('running','succeeded','failed','cancelled'))
) STRICT;
CREATE INDEX children ON runs(parent, state);

-- Labels and model metadata only. No provider request or response bodies.
CREATE TABLE events (
    seq INTEGER PRIMARY KEY,
    at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
    run_id INTEGER NOT NULL REFERENCES runs(id),
    payload TEXT NOT NULL CHECK(json_valid(payload)),
    call_id TEXT GENERATED ALWAYS AS (payload ->> 'call_id') VIRTUAL,
    UNIQUE(run_id, call_id)
) STRICT;
CREATE INDEX history ON events(run_id, seq);
PRAGMA user_version = 1;
