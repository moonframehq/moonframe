use {
    anyhow::{Context, Result, ensure},
    rusqlite::{Connection, TransactionBehavior},
};

// Append only. The one-based position is the SQLite user_version.
const MIGRATIONS: &[&str] = &[
    include_str!("../../migrations/001_initial.sql"),
    include_str!("../../migrations/002_cache_usage.sql"),
    include_str!("../../migrations/003_plugin_jobs.sql"),
    include_str!("../../migrations/004_plugin_run_app.sql"),
    include_str!("../../migrations/005_plugin_run_last.sql"),
];

fn version(db: &Connection) -> Result<usize> {
    let current: i64 = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let current = usize::try_from(current).context("invalid database version")?;
    ensure!(
        current <= MIGRATIONS.len(),
        "unsupported database version {current} (latest supported is {})",
        MIGRATIONS.len()
    );
    Ok(current)
}

pub(super) fn prepare(db: &mut Connection) -> Result<()> {
    // Reject newer files before changing the persistent journal mode.
    let current = version(db)?;
    db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;")?;
    if current == MIGRATIONS.len() {
        return Ok(());
    }

    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // A different opener may have upgraded the file while we waited.
    let current = version(&tx)?;
    for (index, sql) in MIGRATIONS.iter().enumerate().skip(current) {
        let step = index + 1;
        tx.execute_batch(sql)
            .with_context(|| format!("scheduler migration {step} failed"))?;
        tx.pragma_update(None, "user_version", i64::try_from(step)?)?;
    }
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_and_v2_databases_reach_the_latest_version_once() -> Result<()> {
        for initial in [0, 2] {
            let temp = tempfile::tempdir()?;
            let path = temp.path().join("scheduler.sqlite");
            let db = Connection::open(&path)?;
            for sql in &MIGRATIONS[..initial] {
                db.execute_batch(sql)?;
            }
            db.pragma_update(None, "user_version", i64::try_from(initial)?)?;
            if initial == 2 {
                db.execute("INSERT INTO grants VALUES('test','demo','agent','')", [])?;
            }
            drop(db);

            let db = crate::store::open(&path)?;
            assert_eq!(version(&db)?, MIGRATIONS.len());
            if initial == 2 {
                assert!(
                    db.prepare("SELECT 1 FROM grants WHERE token='test'")?
                        .exists([])?
                );
            }
            let schema_version = |db: &Connection| {
                db.pragma_query_value(None, "schema_version", |row| row.get::<_, i64>(0))
            };
            let before = schema_version(&db)?;
            drop(db);
            let db = crate::store::open(&path)?;
            assert_eq!(schema_version(&db)?, before);
            assert_eq!(version(&db)?, MIGRATIONS.len());
        }
        Ok(())
    }

    #[test]
    fn failed_upgrade_rolls_back_all_pending_steps_and_can_retry() -> Result<()> {
        let mut db = Connection::open_in_memory()?;
        // A conflicting table makes step two fail after step one stamped its version.
        db.execute_batch("CREATE TABLE cache_usage (old INTEGER);")?;
        let error = prepare(&mut db)
            .err()
            .context("expected migration failure")?;
        assert!(error.to_string().contains("migration 2"));
        assert_eq!(version(&db)?, 0);
        assert!(!db.table_exists(None, "records")?);
        db.execute_batch("DROP TABLE cache_usage;")?;
        prepare(&mut db)?;
        assert_eq!(version(&db)?, MIGRATIONS.len());
        Ok(())
    }

    #[test]
    fn newer_database_is_rejected_before_changing_journal_or_schema() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("scheduler.sqlite");
        let db = Connection::open(&path)?;
        let future = i64::try_from(MIGRATIONS.len())? + 1;
        db.pragma_update(None, "user_version", future)?;
        db.pragma_update(None, "journal_mode", "DELETE")?;
        drop(db);
        assert!(crate::store::open(&path).is_err());
        let db = Connection::open(&path)?;
        let current: i64 = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
        let mode: String = db.pragma_query_value(None, "journal_mode", |row| row.get(0))?;
        assert_eq!(current, future);
        assert_eq!(mode, "delete");
        assert!(!db.table_exists(None, "records")?);
        Ok(())
    }
}
