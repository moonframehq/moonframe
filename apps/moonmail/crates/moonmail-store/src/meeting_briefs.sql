-- Meeting Briefs: cached dossiers and optional AI summaries per calendar event.
CREATE TABLE IF NOT EXISTS meeting_briefs (
    account TEXT NOT NULL,
    calendar_id TEXT NOT NULL,
    event_id TEXT NOT NULL,
    event_etag TEXT NOT NULL,
    event_title TEXT NOT NULL,
    event_start TEXT NOT NULL,
    dossier_json TEXT NOT NULL,
    ai_summary TEXT,
    generated_at INTEGER NOT NULL,
    last_mail_id INTEGER NOT NULL,
    PRIMARY KEY(account, calendar_id, event_id)
);

CREATE TABLE IF NOT EXISTS meeting_brief_settings (
    singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
    enabled INTEGER NOT NULL DEFAULT 1,
    lead_minutes INTEGER NOT NULL DEFAULT 240,
    external_only INTEGER NOT NULL DEFAULT 1
);

INSERT OR IGNORE INTO meeting_brief_settings(singleton, enabled, lead_minutes, external_only)
VALUES (1, 1, 240, 1);
