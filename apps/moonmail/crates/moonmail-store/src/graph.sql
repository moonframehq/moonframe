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
