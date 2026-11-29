-- 0001: sessões do Session Manager e log de eventos do Core.

CREATE TABLE sessions (
    id          TEXT PRIMARY KEY NOT NULL,
    title       TEXT NOT NULL,
    state       TEXT NOT NULL,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
) STRICT;

CREATE TABLE events (
    sequence        INTEGER PRIMARY KEY AUTOINCREMENT,
    event_id        TEXT NOT NULL UNIQUE,
    event_type      TEXT NOT NULL,
    timestamp       TEXT NOT NULL,
    correlation_id  TEXT NOT NULL,
    causation_id    TEXT,
    source          TEXT NOT NULL,
    payload         TEXT NOT NULL
) STRICT;

CREATE INDEX events_by_correlation ON events (correlation_id, sequence);
