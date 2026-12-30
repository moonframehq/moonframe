-- The process of the app a run was handed to: another copy that opens leaves
-- the runs of one still there alone.
ALTER TABLE plugin_runs ADD COLUMN app INTEGER;
