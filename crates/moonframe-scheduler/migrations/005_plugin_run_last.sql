-- The job got another time while this run went on: if it fails, it is over.
ALTER TABLE plugin_runs ADD COLUMN last INTEGER NOT NULL DEFAULT 0;
