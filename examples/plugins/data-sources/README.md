# Data Sources

Enable **Data Sources** in Simple's Plugins window or ask a chat to turn on
`bundled/data-sources`. The guarded activity `data-sources` opens on approval.
Click **Choose file** and select a UTF-8 CSV with headers or a standalone
SQLite database (`.db`, `.sqlite`, `.sqlite3`).

- Select a table, then click column names to include or exclude them.
- Type a literal substring and press Return or click **Filter**. Search covers
  the selected columns and ignores ASCII case. Choose 10, 25 or 50 rows.
- Under **Chart by**, choose a column. Numeric values share a zero line,
  with negative bars to the left. Text shows counts by value on this page.
  Click **Table** to go back.
- **Refresh** rereads the file and returns to the initial table and page.
  **Close** releases the snapshot. An unsuccessful read leaves the previous
  snapshot in place.

## Local access

The on-demand native provider `data_sources` requires a host file grant for
the exact activity sender. An agent can request plugin activation. Only the
user chooses the file. Generated windows cannot query it. Pages go directly
to the guarded mod in its requesting window. The mod keeps private values
out of saved state. No rows or filenames are published as shared app data.

The provider accepts `open` with the picker's path, `page` with one-based
table and optional column ordinals (`projection`), optional `filter`, zero-based
`offset` and `limit`, and `refresh` or `close` without a path. SQL and extra
fields are refused. A page contains the table and column names, selected
ordinals, display rows, and whether more rows are available.

CSV data is imported into memory. SQLite uses a read-only connection to a
private local temporary copy, removed when the snapshot is dropped. Close
the source database in other apps or export a standalone copy if it has a
pending journal. Views, virtual tables and generated columns are excluded.
Blobs show byte counts and text cells show the first 512 bytes.

The limits are 32 MiB per file, 200,000 CSV records, 128 tables and columns,
16 projected columns, 256 bytes per name or filter, and offset 1,000,000.
The provider keeps the four most recently opened or refreshed snapshots,
one per window and sender. Opening another can evict the oldest.

Run `just test-plugins data-sources` for the activity, and the Rust
`data_sources` tests in `moonframe-store` and `moonframe` for the readers,
picker grants, private delivery and installation.
