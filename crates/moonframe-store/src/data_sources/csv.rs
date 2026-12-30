//! Comma-delimited UTF-8 records. Stream one row at a time into a private
//! in-memory table so CSV and SQLite have the same paging and filtering.

use {
    super::{MAX_COLUMNS, quoted, valid},
    rusqlite::{Connection, params_from_iter},
    std::{collections::BTreeSet, iter::Peekable, str::Chars},
};

const MAX_RECORDS: usize = 200_000;
const INVALID: &str = "Cannot load this CSV file.";

pub(super) fn import(bytes: &[u8]) -> Result<Connection, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "Choose a UTF-8 CSV file.")?;
    if text.contains('\0') {
        return Err("CSV cannot contain NUL bytes.".into());
    }
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    let headers = record(&mut chars)?.ok_or("The CSV is empty.")?;
    let mut unique = BTreeSet::new();
    if headers
        .iter()
        .any(|h| !valid(h) || h.trim().is_empty() || !unique.insert(h.to_ascii_lowercase()))
    {
        return Err(
            "Use distinct, nonempty column names of up to 256 bytes in the first row.".into(),
        );
    }
    let mut db = Connection::open_in_memory().map_err(|_| INVALID)?;
    let fields = headers
        .iter()
        .map(|h| format!("{} TEXT", quoted(h)))
        .collect::<Vec<_>>()
        .join(",");
    db.execute(&format!("CREATE TABLE csv ({fields})"), [])
        .map_err(|_| INVALID)?;
    let marks = vec!["?"; headers.len()].join(",");
    let tx = db.transaction().map_err(|_| INVALID)?;
    {
        let mut insert = tx
            .prepare(&format!("INSERT INTO csv VALUES ({marks})"))
            .map_err(|_| INVALID)?;
        let mut count = 0;
        while let Some(row) = record(&mut chars)? {
            count += 1;
            if count > MAX_RECORDS {
                return Err("Choose a CSV with up to 200,000 records.".into());
            }
            if row.len() != headers.len() {
                return Err(format!(
                    "CSV record {} has {} fields, expected {}.",
                    count + 1,
                    row.len(),
                    headers.len()
                ));
            }
            insert.execute(params_from_iter(row)).map_err(|_| INVALID)?;
        }
    }
    tx.commit().map_err(|_| INVALID)?;
    Ok(db)
}

fn record(chars: &mut Peekable<Chars<'_>>) -> Result<Option<Vec<String>>, String> {
    while chars.next_if(|c| matches!(c, '\r' | '\n')).is_some() {}
    if chars.peek().is_none() {
        return Ok(None);
    }
    let mut row = Vec::new();
    loop {
        if row.len() == MAX_COLUMNS {
            return Err("Choose a CSV with up to 128 columns.".into());
        }
        let mut field = String::new();
        if chars.next_if_eq(&'"').is_some() {
            loop {
                match chars.next() {
                    Some('"') if chars.next_if_eq(&'"').is_some() => field.push('"'),
                    Some('"') => break,
                    Some(c) => field.push(c),
                    None => return Err("Unclosed quote in CSV.".into()),
                }
            }
        } else {
            while let Some(c) = chars.next_if(|c| !matches!(c, ',' | '\r' | '\n')) {
                if c == '"' {
                    return Err("Unexpected quote in CSV.".into());
                }
                field.push(c);
            }
        }
        row.push(field);
        match chars.next() {
            Some(',') => {},
            Some('\r' | '\n') | None => return Ok(Some(row)),
            _ => return Err("Expected a comma or newline after a quoted field.".into()),
        }
    }
}
