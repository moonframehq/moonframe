-- Reply Zero: per-thread To Reply / Awaiting Reply state and follow-up nudges.
-- Additive and idempotent, so it runs on every open without a schema version.

CREATE TABLE IF NOT EXISTS reply_threads (
    account TEXT NOT NULL,
    thread_ref TEXT NOT NULL,
    state TEXT NOT NULL CHECK(state IN ('to_reply', 'awaiting_reply', 'none')),
    source TEXT NOT NULL DEFAULT 'heuristic' CHECK(source IN ('heuristic', 'ai', 'manual')),
    last_message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    last_at INTEGER NOT NULL,
    last_from_own INTEGER NOT NULL DEFAULT 0,
    counterparty TEXT NOT NULL DEFAULT '',
    reason TEXT NOT NULL DEFAULT '',
    dismissed_at_message_id INTEGER,
    snoozed_until INTEGER,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY(account, thread_ref)
);

CREATE INDEX IF NOT EXISTS reply_threads_state_at
    ON reply_threads(state, last_at DESC);

CREATE INDEX IF NOT EXISTS reply_threads_last_message
    ON reply_threads(last_message_id);

CREATE TABLE IF NOT EXISTS reply_zero_settings (
    singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
    enabled INTEGER NOT NULL DEFAULT 1,
    to_reply_days INTEGER NOT NULL DEFAULT 3,
    awaiting_days INTEGER NOT NULL DEFAULT 3,
    include_cc INTEGER NOT NULL DEFAULT 0
);

INSERT OR IGNORE INTO reply_zero_settings(singleton, enabled, to_reply_days, awaiting_days, include_cc)
VALUES (1, 1, 3, 3, 0);

CREATE TABLE IF NOT EXISTS reply_zero_dirty (
    account TEXT PRIMARY KEY
);
