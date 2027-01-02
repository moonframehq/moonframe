//! What one plugin may keep, whatever mods it brings, and how long what it
//! published stays once it is gone.

use super::*;

/// Streams of a plugin, all its mods together.
pub(crate) const MAX_THEIRS: i64 = 64;
/// Streams a plugin follows, all its mods together.
pub(crate) const MAX_THEIR_FOLLOWS: i64 = 256;
/// Bytes of data kept of a plugin, or of a mod of no plugin. The newest event
/// of each stream always fits.
pub(crate) const MAX_THEIR_BYTES: i64 = 16 * 1024 * 1024;
/// What is left once it is over: making room looks at every event it has.
const LEFT_BYTES: i64 = MAX_THEIR_BYTES / 4 * 3;
/// Events of a plugin that is gone or off are kept so long for when it is back.
const GONE_AGE: i64 = 90 * DAY;

/// The streams counted together with those of `?1`, a package, or none for the
/// mod `?2`.
const THEIRS: &str = "s.package = ?1 AND (?1 != '' OR s.owner = ?2)";

/// Lets the oldest events of `by` go when it keeps too much in all its streams,
/// but for the newest of each.
pub(super) fn squeeze(tx: &Transaction<'_>, by: Publisher<'_>) -> rusqlite::Result<()> {
    let whose = params![by.package, by.owner];
    let mut left: i64 = tx
        .prepare_cached(&format!(
            "SELECT coalesce(sum(s.bytes), 0) FROM streams s WHERE {THEIRS}"
        ))?
        .query_row(whose, |row| row.get(0))?;
    if left <= MAX_THEIR_BYTES {
        return Ok(());
    }
    let mut going: Vec<(String, i64, i64)> = Vec::new();
    {
        let mut oldest = tx.prepare_cached(&format!(
            "SELECT e.stream, e.seq, length(CAST(e.data AS BLOB))
             FROM events e JOIN streams s ON s.name = e.stream
             WHERE {THEIRS} AND e.seq < s.last ORDER BY e.at, e.stream, e.seq"
        ))?;
        let mut rows = oldest.query(whose)?;
        while left > LEFT_BYTES {
            let Some(row) = rows.next()? else {
                break;
            };
            let size = row.get(2)?;
            going.push((row.get(0)?, row.get(1)?, size));
            left -= size;
        }
    }
    let mut drop = tx.prepare_cached("DELETE FROM events WHERE stream = ?1 AND seq = ?2")?;
    let mut free = tx.prepare_cached("UPDATE streams SET bytes = bytes - ?2 WHERE name = ?1")?;
    for (stream, seq, size) in going {
        drop.execute(params![stream, seq])?;
        free.execute(params![stream, size])?;
    }
    Ok(())
}

/// Sees that the plugin of `owner`, `<mod> (<package>)` as the engine names it,
/// may follow one more stream. One of no plugin has only the limit of a mod.
pub(super) fn room_to_follow(tx: &Transaction<'_>, owner: &str) -> Result<(), String> {
    let Some(at) = owner.find(" (") else {
        return Ok(());
    };
    let package = &owner[at..];
    let many: i64 = tx
        .query_row(
            "SELECT count(*) FROM follows WHERE substr(owner, -length(?1)) = ?1",
            [package],
            |row| row.get(0),
        )
        .map_err(told)?;
    if many >= MAX_THEIR_FOLLOWS {
        return Err(format!(
            "the mods of `{}` follow {MAX_THEIR_FOLLOWS} streams together, the most there can be",
            package.trim_matches([' ', '(', ')'])
        ));
    }
    Ok(())
}

/// Drops `stream` whole. Its numbers start over if it comes back, so it is one
/// nobody follows.
pub(super) fn drop_stream(tx: &Transaction<'_>, stream: &str) -> Result<(), String> {
    for sql in [
        "DELETE FROM events WHERE stream = ?1",
        "DELETE FROM keys WHERE stream = ?1",
        "DELETE FROM streams WHERE name = ?1",
    ] {
        tx.execute(sql, [stream]).map_err(told)?;
    }
    Ok(())
}

impl Store {
    /// Lets go of what plugins published that are gone or off for long, as `on`
    /// says of a package. It counts from when they were first missed, not from
    /// their last event: a list that can't be read once loses nothing.
    pub(crate) fn sweep(
        &mut self,
        mut on: impl FnMut(&str) -> bool,
        now: i64,
    ) -> Result<(), String> {
        self.change(|tx| {
            let packages = tx
                .prepare("SELECT DISTINCT package FROM streams WHERE package != ''")
                .and_then(|mut all| {
                    all.query_map([], |row| row.get(0))?
                        .collect::<rusqlite::Result<Vec<String>>>()
                })
                .map_err(told)?;
            for package in packages {
                let sql = if on(&package) {
                    "UPDATE streams SET gone = NULL WHERE package = ?1 AND ?2 NOT NULL"
                } else {
                    "UPDATE streams SET gone = coalesce(gone, ?2) WHERE package = ?1"
                };
                tx.execute(sql, params![package, now]).map_err(told)?;
            }
            let old = tx
                .prepare(
                    "SELECT name, EXISTS (SELECT 1 FROM follows WHERE stream = name)
                     FROM streams WHERE gone < ?1",
                )
                .and_then(|mut all| {
                    all.query_map([now - GONE_AGE], |row| Ok((row.get(0)?, row.get(1)?)))?
                        .collect::<rusqlite::Result<Vec<(String, bool)>>>()
                })
                .map_err(told)?;
            for (stream, followed) in old {
                if !followed {
                    drop_stream(tx, &stream)?;
                    continue;
                }
                // Its numbers go on, for who follows.
                for sql in [
                    "DELETE FROM events WHERE stream = ?1",
                    "DELETE FROM keys WHERE stream = ?1",
                    "UPDATE streams SET bytes = 0 WHERE name = ?1",
                ] {
                    tx.execute(sql, [&stream]).map_err(told)?;
                }
            }
            Ok(())
        })
    }
}

#[cfg(test)]
#[path = "limits_tests.rs"]
mod tests;
