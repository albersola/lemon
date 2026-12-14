CREATE TABLE sessions (
    id             TEXT PRIMARY KEY,
    name           TEXT NOT NULL,
    command        TEXT NOT NULL,
    cwd            TEXT NOT NULL,
    project        TEXT,
    repo           TEXT,
    worktree       TEXT,
    branch         TEXT,
    base_ref       TEXT,
    started_at     INTEGER NOT NULL,
    ended_at       INTEGER,
    exit_code      INTEGER,
    state          TEXT NOT NULL CHECK (state IN ('live', 'exited', 'lost')),
    holder_version TEXT NOT NULL
) STRICT;

CREATE TABLE projects_recent (
    path      TEXT PRIMARY KEY,
    last_used INTEGER NOT NULL
) STRICT;
