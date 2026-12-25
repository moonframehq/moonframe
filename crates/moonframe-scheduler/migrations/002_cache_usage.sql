CREATE TABLE cache_usage (
    scope TEXT,
    kind TEXT,
    entries INTEGER NOT NULL,
    PRIMARY KEY (scope, kind)
);

-- Version 1 kept both roles' replay keys and snapshots in the same buckets.
INSERT INTO cache_usage (scope, kind, entries)
SELECT scope, kind, count(*) FROM records
WHERE kind IN ('request', 'page', 'cursor')
GROUP BY scope, kind;

-- Cache records are insert-only until expiry. Maintain counts in the same
-- transaction so a callback never needs to scan a month of receipts.
CREATE TRIGGER cache_insert AFTER INSERT ON records
WHEN NEW.kind IN ('request', 'receiver_request', 'page', 'receiver_page', 'cursor')
BEGIN
    INSERT INTO cache_usage (scope, kind, entries) VALUES (NEW.scope, NEW.kind, 1)
    ON CONFLICT (scope, kind) DO UPDATE SET entries = entries + 1;
END;

CREATE TRIGGER cache_delete AFTER DELETE ON records
WHEN OLD.kind IN ('request', 'receiver_request', 'page', 'receiver_page', 'cursor')
BEGIN
    UPDATE cache_usage SET entries = entries - 1
    WHERE scope = OLD.scope AND kind = OLD.kind;
END;
