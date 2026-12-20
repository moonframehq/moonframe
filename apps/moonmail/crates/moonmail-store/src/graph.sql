-- Durable state for Microsoft Graph mail sync. Additive and idempotent, so it
-- runs on every open without a schema version bump. Epoch zero is shared with
-- non-IMAP transports; IMAP UIDVALIDITY values are strictly positive.
CREATE TABLE IF NOT EXISTS graph_folders (
    mailbox INTEGER PRIMARY KEY REFERENCES mailboxes(id),
    account TEXT NOT NULL,
    remote TEXT NOT NULL,
    delta_link TEXT,
    UNIQUE(account, remote)
);
CREATE TABLE IF NOT EXISTS graph_emails (
    uid INTEGER PRIMARY KEY AUTOINCREMENT CHECK(uid BETWEEN 1 AND 4294967295),
    account TEXT NOT NULL,
    remote TEXT NOT NULL,
    UNIQUE(account, remote)
);
CREATE TABLE IF NOT EXISTS graph_deletion_revisions (
    mailbox INTEGER PRIMARY KEY,
    revision INTEGER NOT NULL
);
CREATE TRIGGER IF NOT EXISTS graph_deletion_arrival AFTER INSERT ON occurrences WHEN NEW.epoch=0
    AND EXISTS(SELECT 1 FROM graph_folders WHERE mailbox=NEW.mailbox_id)
BEGIN
    INSERT INTO graph_deletion_revisions VALUES(NEW.mailbox_id, 1)
    ON CONFLICT(mailbox) DO UPDATE SET revision = revision + 1;
END;
CREATE TABLE IF NOT EXISTS graph_folder_cursors (
    mailbox INTEGER PRIMARY KEY REFERENCES mailboxes(id),
    next_link TEXT NOT NULL,
    resyncing INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS graph_resync_seen (
    mailbox INTEGER NOT NULL REFERENCES mailboxes(id),
    remote TEXT NOT NULL,
    PRIMARY KEY(mailbox, remote)
);
CREATE TABLE IF NOT EXISTS graph_draft_flags (
    account TEXT NOT NULL,
    remote TEXT NOT NULL,
    is_draft INTEGER NOT NULL,
    PRIMARY KEY(account, remote)
);
CREATE TABLE IF NOT EXISTS graph_draft_revisions (
    account TEXT NOT NULL,
    remote TEXT NOT NULL,
    change_key TEXT,
    needs_refresh INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY(account, remote)
);
CREATE TABLE IF NOT EXISTS graph_draft_cleanups (
    id INTEGER PRIMARY KEY,
    account TEXT NOT NULL,
    remote TEXT NOT NULL,
    draft_id TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'queued' CHECK(state IN ('queued','unknown','done','unsupported')),
    UNIQUE(account, remote)
);
DROP TRIGGER IF EXISTS draft_cleanup;
CREATE TRIGGER draft_cleanup BEFORE DELETE ON drafts WHEN OLD.remote_uid IS NOT NULL BEGIN
    INSERT OR IGNORE INTO expunge_operations(account,mailbox,epoch,uid,draft_id)
    SELECT OLD.account,OLD.remote_mailbox,OLD.remote_epoch,OLD.remote_uid,OLD.id
    WHERE OLD.remote_epoch>0;
    INSERT OR IGNORE INTO graph_draft_cleanups(account,remote,draft_id)
    SELECT OLD.account,e.remote,OLD.id
    FROM graph_emails e
    WHERE OLD.remote_epoch=0 AND e.account=OLD.account AND e.uid=OLD.remote_uid;
END;
DROP TRIGGER IF EXISTS draft_account_change;
CREATE TRIGGER draft_account_change AFTER UPDATE OF account ON drafts
WHEN NEW.account<>OLD.account AND OLD.remote_uid IS NOT NULL BEGIN
    INSERT OR IGNORE INTO expunge_operations(account,mailbox,epoch,uid,draft_id)
    SELECT OLD.account,OLD.remote_mailbox,OLD.remote_epoch,OLD.remote_uid,OLD.id
    WHERE OLD.remote_epoch>0;
    INSERT OR IGNORE INTO graph_draft_cleanups(account,remote,draft_id)
    SELECT OLD.account,e.remote,OLD.id
    FROM graph_emails e
    WHERE OLD.remote_epoch=0 AND e.account=OLD.account AND e.uid=OLD.remote_uid;
    UPDATE drafts SET remote_mailbox=NULL,remote_epoch=NULL,remote_uid=NULL,remote_synced_at=NULL,pending_remote_delete=1 WHERE id=NEW.id;
END;
