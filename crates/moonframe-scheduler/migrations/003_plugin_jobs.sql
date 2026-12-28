-- Jobs of plugins, apart from `records`: agents' tools never read these, and
-- they take none of the room or wakes schedules have.
CREATE TABLE plugin_jobs (
    seq INTEGER PRIMARY KEY,
    scope TEXT NOT NULL,
    plugin TEXT NOT NULL,
    mod TEXT NOT NULL,
    name TEXT NOT NULL,
    plan TEXT NOT NULL,
    state TEXT NOT NULL,
    -- The user paused it, which the plugin cannot undo.
    paused INTEGER NOT NULL DEFAULT 0,
    next INTEGER,
    -- Since when its plugin is gone or no longer allowed jobs.
    withheld INTEGER,
    updated INTEGER NOT NULL,
    UNIQUE (scope, plugin, mod, name)
);
CREATE TABLE plugin_runs (
    seq INTEGER PRIMARY KEY,
    run TEXT NOT NULL UNIQUE,
    job INTEGER NOT NULL REFERENCES plugin_jobs (seq) ON DELETE CASCADE,
    state TEXT NOT NULL,
    due INTEGER NOT NULL,
    attempt INTEGER NOT NULL,
    -- When a running one is late to end, or a waiting one is tried again.
    at INTEGER,
    error TEXT,
    updated INTEGER NOT NULL
);
CREATE INDEX plugin_runs_of ON plugin_runs (job, seq);
CREATE INDEX plugin_runs_open ON plugin_runs (at) WHERE at IS NOT NULL;
