ALTER TABLE sessions ADD COLUMN last_activity_at INTEGER NOT NULL DEFAULT 0;

UPDATE sessions
SET last_activity_at = COALESCE(
    (SELECT MAX(ts) FROM chat_events WHERE chat_events.session_id = sessions.id),
    started_at
);
