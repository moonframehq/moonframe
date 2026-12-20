-- Durable arrival event log, event-triggered AI hooks, work queue, durable
-- dedup table, and run audit history. Additive and idempotent so it runs on
-- every open without a schema version of its own.
CREATE TABLE IF NOT EXISTS mail_events (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    at INTEGER NOT NULL,
    kind TEXT NOT NULL DEFAULT 'arrived',
    account TEXT NOT NULL,
    mailbox_id INTEGER NOT NULL REFERENCES mailboxes(id) ON DELETE CASCADE,
    message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    initial_sync INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS mail_events_message ON mail_events(message_id, mailbox_id);

CREATE TABLE IF NOT EXISTS ai_hook_settings (
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    paused INTEGER NOT NULL DEFAULT 0
);
INSERT OR IGNORE INTO ai_hook_settings VALUES (1, 0);

CREATE TABLE IF NOT EXISTS ai_hooks (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    revision INTEGER NOT NULL DEFAULT 1,
    name TEXT NOT NULL UNIQUE,
    enabled INTEGER NOT NULL DEFAULT 0,
    armed_at INTEGER NOT NULL DEFAULT 0,
    mailbox_id INTEGER REFERENCES mailboxes(id) ON DELETE SET NULL,
    smart_mailbox_id INTEGER REFERENCES saved_searches(id) ON DELETE SET NULL,
    source TEXT NOT NULL DEFAULT '',
    predicate TEXT,
    runner TEXT NOT NULL DEFAULT 'auto',
    model TEXT NOT NULL DEFAULT '',
    command TEXT NOT NULL DEFAULT '',
    prompt TEXT NOT NULL,
    profile TEXT NOT NULL DEFAULT 'read_only',
    mail_scope TEXT NOT NULL DEFAULT 'message',
    unread_only INTEGER NOT NULL DEFAULT 1,
    timeout_secs INTEGER NOT NULL DEFAULT 90,
    max_per_hour INTEGER NOT NULL DEFAULT 30
);

CREATE TABLE IF NOT EXISTS ai_hook_queue (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    hook_id INTEGER NOT NULL REFERENCES ai_hooks(id) ON DELETE CASCADE,
    hook_revision INTEGER NOT NULL,
    message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    mailbox_id INTEGER NOT NULL REFERENCES mailboxes(id) ON DELETE CASCADE,
    event_id INTEGER,
    manual INTEGER NOT NULL DEFAULT 0,
    enqueued_at INTEGER NOT NULL,
    UNIQUE(hook_id, message_id)
);

-- Durable automatic-execution dedup record, retained independently of
-- `ai_hook_runs` display-history pruning so old messages never run twice.
CREATE TABLE IF NOT EXISTS ai_hook_seen (
    hook_id INTEGER NOT NULL REFERENCES ai_hooks(id) ON DELETE CASCADE,
    message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    PRIMARY KEY(hook_id, message_id)
);

CREATE TABLE IF NOT EXISTS ai_hook_runs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    hook_id INTEGER NOT NULL,
    hook_revision INTEGER NOT NULL,
    hook_name TEXT NOT NULL,
    message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    mailbox_id INTEGER NOT NULL,
    manual INTEGER NOT NULL DEFAULT 0,
    runner TEXT NOT NULL DEFAULT '',
    profile TEXT NOT NULL DEFAULT 'read_only',
    mail_scope TEXT NOT NULL DEFAULT 'message',
    started_at INTEGER NOT NULL,
    finished_at INTEGER,
    state TEXT NOT NULL,
    summary TEXT NOT NULL DEFAULT '',
    actions_json TEXT NOT NULL DEFAULT '[]',
    draft_id TEXT,
    error TEXT NOT NULL DEFAULT '',
    session_id TEXT,
    token_hash TEXT
);
CREATE INDEX IF NOT EXISTS ai_hook_runs_message ON ai_hook_runs(message_id, id DESC);
CREATE INDEX IF NOT EXISTS ai_hook_runs_rate ON ai_hook_runs(hook_id, started_at);

-- Never silently broaden a hook to "All Inboxes" if its scoped saved search or
-- physical folder is deleted: disable it and clear pending automatic jobs.
CREATE TRIGGER IF NOT EXISTS ai_hooks_disable_on_search_delete
BEFORE DELETE ON saved_searches
BEGIN
    DELETE FROM ai_hook_queue
     WHERE manual=0 AND hook_id IN (SELECT id FROM ai_hooks WHERE smart_mailbox_id=OLD.id);
    UPDATE ai_hooks SET enabled=0, smart_mailbox_id=NULL WHERE smart_mailbox_id=OLD.id;
END;

CREATE TRIGGER IF NOT EXISTS ai_hooks_disable_on_mailbox_delete
BEFORE DELETE ON mailboxes
BEGIN
    DELETE FROM ai_hook_queue
     WHERE manual=0 AND hook_id IN (SELECT id FROM ai_hooks WHERE mailbox_id=OLD.id);
    UPDATE ai_hooks SET enabled=0, mailbox_id=NULL WHERE mailbox_id=OLD.id;
END;
