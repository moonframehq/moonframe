//! Local snapshots for the Data Sources activity. Only the caller can open a
//! user file. SQLite sees a private copy, never the picked path, its URI
//! parameters, attached files or neighbouring journals.

mod csv;

use {
    rusqlite::{Connection, OpenFlags, config::DbConfig, params, types::ValueRef},
    serde_json::{Value, json},
    std::{collections::BTreeSet, io::Read},
    tempfile::TempDir,
};

#[cfg(test)]
mod tests;

const MAX_BYTES: usize = 32 * 1024 * 1024;
const MAX_TABLES: usize = 128;
const MAX_COLUMNS: usize = 128;
const MAX_NAME: usize = 256;
const MAX_PROJECTION: usize = 16;
const MAX_LIMIT: usize = 50;
const MAX_OFFSET: usize = 1_000_000;
const INVALID: &str = "Cannot read this database. Choose an unencrypted, standalone SQLite file.";

/// The result of reading a single, previously authorized regular file. The
/// connection must close before the temporary database is removed.
pub struct Snapshot {
    db: Connection,
    _directory: Option<TempDir>,
    tables: Vec<String>,
}

fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn valid(name: &str) -> bool {
    !name.is_empty() && name.len() <= MAX_NAME && !name.contains('\0')
}

impl Snapshot {
    /// Read a bounded UTF-8 CSV with headers or an ordinary SQLite 3 database.
    pub fn read(reader: impl Read, csv: bool) -> Result<Self, String> {
        let mut bytes = Vec::new();
        reader
            .take((MAX_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|_| "Could not read the selected file.")?;
        if bytes.len() > MAX_BYTES {
            return Err("Choose a file up to 32 MiB.".into());
        }
        let (db, directory) = if csv {
            (csv::import(&bytes)?, None)
        } else {
            if !bytes.starts_with(b"SQLite format 3\0") {
                return Err(INVALID.into());
            }
            // Keep any sidecars SQLite creates for WAL-mode snapshots
            // inside the same private directory and remove them together.
            let builder = &mut tempfile::Builder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                builder.permissions(std::fs::Permissions::from_mode(0o700));
            }
            let directory = builder
                .tempdir()
                .map_err(|_| "Cannot create a local snapshot.")?;
            let copy = directory.path().join("snapshot.db");
            std::fs::write(&copy, bytes).map_err(|_| "Cannot save a local snapshot.")?;
            let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
            let db = Connection::open_with_flags(copy, flags).map_err(|_| INVALID)?;
            db.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)
                .map_err(|_| INVALID)?;
            (db, Some(directory))
        };
        db.execute_batch(
            "PRAGMA trusted_schema=OFF; PRAGMA temp_store=MEMORY; PRAGMA query_only=ON;",
        )
        .map_err(|_| INVALID)?;
        // Only ordinary tables. A view or virtual table may execute code
        // when selected. Generated columns are similarly excluded below.
        let mut tables = names(&db, "PRAGMA main.table_list", MAX_TABLES, |row| {
            Ok(row.get_ref(2)?.as_str().ok() == Some("table")
                && !row.get::<_, String>(1)?.starts_with("sqlite_"))
        })?;
        tables.sort();
        if tables.is_empty() {
            return Err("No ordinary tables found.".into());
        }
        Ok(Self {
            db,
            _directory: directory,
            tables,
        })
    }

    /// One-based ordinals are resolved against this snapshot. An empty
    /// projection selects the first columns. Filter is a literal substring
    /// in any projected column, case insensitive for ASCII.
    pub fn page(
        &self,
        table: usize,
        projection: &[usize],
        filter: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Value, String> {
        if !(1..=MAX_LIMIT).contains(&limit) || offset > MAX_OFFSET {
            return Err("Use 1–50 rows and an offset up to 1,000,000.".into());
        }
        if filter.len() > 256 || filter.contains('\0') {
            return Err("Use a filter of at most 256 bytes.".into());
        }
        let name = table
            .checked_sub(1)
            .and_then(|i| self.tables.get(i))
            .ok_or("Unknown table.")?;
        let columns = names(
            &self.db,
            &format!("PRAGMA main.table_xinfo({})", quoted(name)),
            MAX_COLUMNS,
            |row| Ok(row.get::<_, i64>(6)? == 0),
        )?;
        if columns.is_empty() {
            return Err("No readable columns in this table.".into());
        }
        let selected = if projection.is_empty() {
            (1..=columns.len().min(MAX_PROJECTION)).collect::<Vec<_>>()
        } else {
            projection.to_vec()
        };
        let mut unique = BTreeSet::new();
        if selected.len() > MAX_PROJECTION
            || selected
                .iter()
                .any(|&i| i == 0 || i > columns.len() || !unique.insert(i))
        {
            return Err("Choose up to 16 distinct columns from the current table.".into());
        }
        // Only identifiers read back from SQLite and quoted as identifiers
        // enter the statement. All values stay bound parameters.
        let fields: Vec<_> = selected.iter().map(|&i| quoted(&columns[i - 1])).collect();
        let matches = fields
            .iter()
            .map(|field| format!("instr(lower(CAST({field} AS TEXT)), lower(?1)) > 0"))
            .collect::<Vec<_>>()
            .join(" OR ");
        let sql = format!(
            "SELECT {} FROM main.{} NOT INDEXED WHERE ?1 = '' OR ({matches}) LIMIT ?2 OFFSET ?3",
            fields.join(","),
            quoted(name)
        );
        let mut stmt = self.db.prepare(&sql).map_err(|_| INVALID)?;
        let mut cursor = stmt
            .query(params![filter, limit as i64 + 1, offset as i64])
            .map_err(|_| INVALID)?;
        let mut rows = Vec::new();
        let mut more = false;
        while let Some(row) = cursor.next().map_err(|_| INVALID)? {
            if rows.len() == limit {
                more = true;
                break;
            }
            let mut cells = Vec::new();
            for i in 0..selected.len() {
                cells.push(display(row.get_ref(i).map_err(|_| INVALID)?));
            }
            rows.push(cells);
        }
        Ok(json!({
            "tables": self.tables, "table": table, "columns": columns,
            "projection": selected, "rows": rows, "offset": offset, "limit": limit,
            "more": more && offset + limit <= MAX_OFFSET, "capped": more && offset + limit > MAX_OFFSET,
        }))
    }
}

fn names(
    db: &Connection,
    sql: &str,
    max: usize,
    include: impl Fn(&rusqlite::Row) -> rusqlite::Result<bool>,
) -> Result<Vec<String>, String> {
    let mut stmt = db.prepare(sql).map_err(|_| INVALID)?;
    let mut result = Vec::new();
    let mut rows = stmt.query([]).map_err(|_| INVALID)?;
    while let Some(row) = rows.next().map_err(|_| INVALID)? {
        if !include(row).map_err(|_| INVALID)? {
            continue;
        }
        let name: &str = row
            .get_ref(1)
            .map_err(|_| INVALID)?
            .as_str()
            .map_err(|_| INVALID)?;
        if result.len() == max || !valid(name) {
            return Err("Use up to 128 tables and columns with names of 1–256 bytes.".into());
        }
        result.push(name.to_owned());
    }
    Ok(result)
}

fn display(value: ValueRef<'_>) -> String {
    match value {
        ValueRef::Null => "NULL".into(),
        ValueRef::Integer(n) => n.to_string(),
        ValueRef::Real(n) => n.to_string(),
        ValueRef::Blob(bytes) => format!("[{} bytes]", bytes.len()),
        ValueRef::Text(bytes) => {
            let mut text = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]).into_owned();
            if bytes.len() > 512 {
                text.push('…');
            }
            text
        },
    }
}
