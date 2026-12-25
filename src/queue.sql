CREATE TABLE jobs (
    id INTEGER PRIMARY KEY,
    project TEXT NOT NULL,
    event_id TEXT NOT NULL,
    label TEXT NOT NULL,
    due INTEGER NOT NULL CHECK(due >= 0),
    UNIQUE(project, event_id)
) STRICT;
CREATE INDEX due_jobs ON jobs(project, due, id);

-- The latest entry is the current state. No mutable status copy to reconcile.
CREATE TABLE job_events (
    seq INTEGER PRIMARY KEY,
    job_id INTEGER NOT NULL REFERENCES jobs(id),
    state TEXT NOT NULL CHECK(state IN ('pending','running','done','cancelled','review')),
    attempt INTEGER NOT NULL DEFAULT 0 CHECK(attempt >= 0),
    lease_until INTEGER,
    CHECK((state = 'running') = (lease_until IS NOT NULL))
) STRICT;
CREATE INDEX job_history ON job_events(job_id, seq);
PRAGMA user_version = 4;
