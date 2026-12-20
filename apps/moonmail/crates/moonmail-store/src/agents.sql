-- Per-agent API keys (SHA-256 hashes only), per-account x per-action capability
-- grants, global agent access toggle, and undo records for reversible mutations.
-- Additive and idempotent, so it runs on every open without a schema version.
CREATE TABLE IF NOT EXISTS agent_settings (
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    enabled INTEGER NOT NULL DEFAULT 1
);
INSERT OR IGNORE INTO agent_settings(singleton, enabled) VALUES (1, 1);

CREATE TABLE IF NOT EXISTS agent_keys (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    key_hash TEXT NOT NULL UNIQUE,
    key_fingerprint TEXT NOT NULL,
    preset TEXT NOT NULL DEFAULT 'read_only' CHECK(preset IN ('read_only','read_and_organize','full','custom')),
    created_at INTEGER NOT NULL,
    rotated_at INTEGER NOT NULL,
    last_used_at INTEGER,
    revoked_at INTEGER
);

CREATE TABLE IF NOT EXISTS agent_permissions (
    agent_id TEXT NOT NULL REFERENCES agent_keys(id) ON DELETE CASCADE,
    account TEXT NOT NULL,
    capabilities INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (agent_id, account)
);

CREATE TABLE IF NOT EXISTS agent_actions (
    action_id TEXT PRIMARY KEY,
    activity_id INTEGER NOT NULL REFERENCES activity(id) ON DELETE CASCADE,
    agent_id TEXT,
    tool TEXT NOT NULL,
    account TEXT NOT NULL DEFAULT '',
    reversible INTEGER NOT NULL DEFAULT 0,
    undo_payload TEXT,
    undone_at INTEGER,
    undone_by TEXT
);
CREATE INDEX IF NOT EXISTS agent_actions_activity ON agent_actions(activity_id);
CREATE INDEX IF NOT EXISTS agent_actions_agent ON agent_actions(agent_id, undone_at);
