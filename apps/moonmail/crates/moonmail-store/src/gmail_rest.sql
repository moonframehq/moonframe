-- Gmail REST v1 sync state, label bindings, and stable local journal handles.
-- Additive and idempotent, so it runs on every open without a schema version conflict.
CREATE TABLE IF NOT EXISTS gmail_rest_accounts (
    account TEXT PRIMARY KEY,
    email_address TEXT,
    history_id TEXT,
    window_since INTEGER
);
CREATE TABLE IF NOT EXISTS gmail_rest_labels (
    mailbox INTEGER PRIMARY KEY REFERENCES mailboxes(id),
    account TEXT NOT NULL,
    remote TEXT NOT NULL,
    label_type TEXT NOT NULL DEFAULT 'user',
    UNIQUE(account, remote)
);
-- Stable local handles for durable edit journals. Epoch zero is shared with
-- non-IMAP transports; IMAP UIDVALIDITY values are strictly positive.
CREATE TABLE IF NOT EXISTS gmail_rest_messages (
    uid INTEGER PRIMARY KEY AUTOINCREMENT CHECK(uid BETWEEN 1 AND 4294967295),
    account TEXT NOT NULL,
    remote TEXT NOT NULL,
    thread_id TEXT NOT NULL DEFAULT '',
    body_fetched INTEGER NOT NULL DEFAULT 0 CHECK(body_fetched IN (0, 1)),
    UNIQUE(account, remote)
);
CREATE INDEX IF NOT EXISTS gmail_rest_messages_thread
    ON gmail_rest_messages(account, thread_id) WHERE thread_id <> '';
CREATE TABLE IF NOT EXISTS gmail_rest_deletion_revisions (
    mailbox INTEGER PRIMARY KEY,
    revision INTEGER NOT NULL
);
CREATE TRIGGER IF NOT EXISTS gmail_rest_deletion_arrival AFTER INSERT ON occurrences WHEN NEW.epoch=0
    AND EXISTS(SELECT 1 FROM gmail_rest_labels WHERE mailbox=NEW.mailbox_id)
BEGIN
    INSERT INTO gmail_rest_deletion_revisions VALUES(NEW.mailbox_id, 1)
    ON CONFLICT(mailbox) DO UPDATE SET revision=revision+1;
END;
-- Baseline historyId preserved across interrupted initial/full syncs so resuming
-- never skips remote changes made while paused.
CREATE TABLE IF NOT EXISTS gmail_rest_pending (
    account TEXT PRIMARY KEY,
    history_id TEXT NOT NULL
);
-- Bindings between local composer drafts and Gmail REST draft resources.
-- Kept separate from `drafts.remote_uid` so deleting a Gmail draft never
-- collides with the IMAP/JMAP `expunge_operations` trigger constraint.
CREATE TABLE IF NOT EXISTS gmail_rest_drafts (
    account TEXT NOT NULL,
    draft_id TEXT NOT NULL,
    remote_draft_id TEXT NOT NULL,
    remote_message_id TEXT NOT NULL DEFAULT '',
    synced_revision INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (account, draft_id),
    UNIQUE (account, remote_draft_id)
);
CREATE TABLE IF NOT EXISTS gmail_rest_draft_deletions (
    id INTEGER PRIMARY KEY,
    account TEXT NOT NULL,
    remote_draft_id TEXT NOT NULL,
    UNIQUE (account, remote_draft_id)
);
CREATE TRIGGER IF NOT EXISTS gmail_rest_draft_cleanup BEFORE DELETE ON drafts
    WHEN EXISTS(SELECT 1 FROM gmail_rest_drafts WHERE account=OLD.account AND draft_id=OLD.id)
BEGIN
    INSERT OR IGNORE INTO gmail_rest_draft_deletions(account, remote_draft_id)
    SELECT account, remote_draft_id FROM gmail_rest_drafts
    WHERE account=OLD.account AND draft_id=OLD.id;
    DELETE FROM gmail_rest_drafts WHERE account=OLD.account AND draft_id=OLD.id;
END;
CREATE TRIGGER IF NOT EXISTS gmail_rest_draft_account_change AFTER UPDATE OF account ON drafts
    WHEN NEW.account<>OLD.account
     AND EXISTS(SELECT 1 FROM gmail_rest_drafts WHERE account=OLD.account AND draft_id=OLD.id)
BEGIN
    INSERT OR IGNORE INTO gmail_rest_draft_deletions(account, remote_draft_id)
    SELECT account, remote_draft_id FROM gmail_rest_drafts
    WHERE account=OLD.account AND draft_id=OLD.id;
    DELETE FROM gmail_rest_drafts WHERE account=OLD.account AND draft_id=OLD.id;
END;
