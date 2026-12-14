ALTER TABLE sessions ADD COLUMN kind TEXT NOT NULL DEFAULT 'pty' CHECK (kind IN ('pty', 'chat'));
ALTER TABLE sessions ADD COLUMN external_session_id TEXT;
ALTER TABLE sessions ADD COLUMN chat_model TEXT;
ALTER TABLE sessions ADD COLUMN chat_effort TEXT;
ALTER TABLE sessions ADD COLUMN chat_mode TEXT;

CREATE TABLE chat_events (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id TEXT    NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
    ts         INTEGER NOT NULL,
    event_json TEXT    NOT NULL
) STRICT;

CREATE INDEX idx_chat_events_session ON chat_events (session_id, id);
