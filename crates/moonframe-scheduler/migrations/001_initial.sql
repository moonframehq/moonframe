-- Early builds could leave a partly initialized database at version zero.
CREATE TABLE IF NOT EXISTS grants (
    token TEXT PRIMARY KEY,
    scope TEXT,
    role TEXT,
    binding TEXT
);

CREATE TABLE IF NOT EXISTS records (
    seq INTEGER PRIMARY KEY,
    scope TEXT NOT NULL,
    kind TEXT NOT NULL,
    key TEXT NOT NULL,
    body TEXT NOT NULL,
    due INTEGER,
    UNIQUE (scope, kind, key)
);
CREATE INDEX IF NOT EXISTS timer ON records(due) WHERE due IS NOT NULL;
CREATE INDEX IF NOT EXISTS history ON records(scope, kind, seq);
CREATE INDEX IF NOT EXISTS by_job
    ON records(scope, json_extract(body, '$.job_id'), seq)
    WHERE kind = 'run';
CREATE INDEX IF NOT EXISTS active_delivery
    ON records(scope, json_extract(body, '$.binding_id'), seq)
    WHERE kind = 'delivery'
      AND json_extract(body, '$.state') IN ('pending', 'claimed', 'accepted', 'authorized', 'started');

CREATE TABLE IF NOT EXISTS events (
    scope TEXT,
    n INTEGER,
    body TEXT,
    created INTEGER,
    PRIMARY KEY (scope, n)
);
CREATE INDEX IF NOT EXISTS retention ON events(created);

CREATE TABLE IF NOT EXISTS streams (
    scope TEXT PRIMARY KEY,
    n INTEGER NOT NULL
);
