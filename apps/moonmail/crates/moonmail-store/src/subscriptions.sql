-- Bulk Unsubscriber: unsubscribe header index and sender disposition state.
CREATE TABLE IF NOT EXISTS message_unsubscribe (
    message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
    sender_key TEXT NOT NULL,
    sender_kind TEXT NOT NULL,
    display_name TEXT NOT NULL,
    method TEXT NOT NULL,
    one_click_url TEXT,
    one_click_host TEXT,
    web_url TEXT,
    mailto_to TEXT,
    mailto_subject TEXT,
    mailto_body TEXT
);
CREATE INDEX IF NOT EXISTS message_unsubscribe_sender
    ON message_unsubscribe(sender_key, message_id);

-- Older messages stored before subscription indexing are scanned once, in
-- bounded batches, from their immutable blobs: ids in (cursor, upper] remain.
CREATE TABLE IF NOT EXISTS subscription_backfill (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    cursor INTEGER NOT NULL,
    upper INTEGER NOT NULL
);
INSERT OR IGNORE INTO subscription_backfill
    VALUES (1, 0, COALESCE((SELECT MAX(id) FROM messages), 0));

-- Per-sender disposition (approved, unsubscribed, auto_archived) and optional
-- linked folder-entry rule for auto-archiving future mail.
CREATE TABLE IF NOT EXISTS subscription_state (
    sender_key TEXT PRIMARY KEY,
    status TEXT NOT NULL,
    updated_at INTEGER NOT NULL,
    rule_id INTEGER REFERENCES keyword_rules(id) ON DELETE SET NULL
);

-- Per-account linked auto-archive rules for multi-account senders.
CREATE TABLE IF NOT EXISTS subscription_rules (
    sender_key TEXT NOT NULL,
    account TEXT NOT NULL,
    rule_id INTEGER NOT NULL REFERENCES keyword_rules(id) ON DELETE CASCADE,
    PRIMARY KEY (sender_key, account)
);
CREATE INDEX IF NOT EXISTS subscription_rules_rule
    ON subscription_rules(rule_id);
