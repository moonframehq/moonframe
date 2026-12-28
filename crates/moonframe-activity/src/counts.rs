//! How often each action was taken, for a page that shows the most used.

use {
    rusqlite::{Connection, OpenFlags},
    std::path::Path,
};

/// One action, by the mod it went to and its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionCount {
    pub module: String,
    pub name: String,
    pub count: i64,
}

/// The `most` actions the user took most since `since_ms`, from the activity
/// log at `path`, which is only read: clicks, keys, menus and the palette, not
/// typing or scrolling. None without a log.
pub fn most_used(
    path: &Path,
    since_ms: i64,
    most: usize,
) -> Result<Vec<ActionCount>, rusqlite::Error> {
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let connection = Connection::open_with_flags(path, flags)?;
    connection.busy_timeout(crate::schema::BUSY_TIMEOUT)?;
    let mut query = connection.prepare(
        "SELECT module, msg_name, SUM(count) AS times FROM events
         WHERE time_ms >= ?1 AND via IN ('click', 'key', 'menu', 'palette')
         GROUP BY module, msg_name ORDER BY times DESC, module, msg_name LIMIT ?2",
    )?;
    let most = i64::try_from(most).unwrap_or(i64::MAX);
    query
        .query_map([since_ms, most], |row| {
            Ok(ActionCount {
                module: row.get(0)?,
                name: row.get(1)?,
                count: row.get(2)?,
            })
        })?
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        crate::{ActivityLog, Event, Via, writer::now_ms},
    };

    #[test]
    fn the_most_used_come_first_and_typing_does_not_count() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("activity.sqlite");
        assert_eq!(most_used(&path, 0, 5).unwrap(), []);
        let log = ActivityLog::open(&path, "simple", false).unwrap();
        let now = now_ms();
        for (name, via, ago) in [
            ("find", Via::Click, 0),
            ("new", Via::Click, 0),
            ("new", Via::Key, 10),
            ("words", Via::Type, 0),
            ("old", Via::Click, 90_000),
        ] {
            let mut event = Event::new("simple", "shell", via, name);
            event.time_ms = now - ago;
            assert!(log.record(event));
        }
        log.flush();
        let found = most_used(&path, now - 60_000, 5).unwrap();
        let found: Vec<_> = found.iter().map(|one| (&*one.name, one.count)).collect();
        assert_eq!(found, [("new", 2), ("find", 1)]);
        assert_eq!(most_used(&path, 0, 1).unwrap().len(), 1);
    }
}
