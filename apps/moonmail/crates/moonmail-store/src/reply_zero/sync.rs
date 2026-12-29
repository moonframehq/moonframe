//! Dirty-account tracking for Reply Zero when identities or mailbox roles change.
use {
    super::{
        DEFAULT_REBUILD_LIMIT, NON_EXCLUDED_MAILBOX, load_settings, now_unix_secs,
        recompute_thread_on,
    },
    crate::{Archive, Result},
    rusqlite::{Connection, params},
    std::collections::{HashMap, HashSet},
};

/// Mark `account` as needing a bounded Reply Zero recompute after an identity
/// or mailbox-role change. Cheap O(1) write so unchanged opens stay fast.
pub(crate) fn mark_account_dirty_on(db: &Connection, account: &str) -> Result<()> {
    if account.is_empty() {
        return Ok(());
    }
    db.execute(
        "INSERT OR IGNORE INTO reply_zero_dirty(account) VALUES (?1)",
        [account],
    )?;
    Ok(())
}

/// Mark every account that currently owns mailboxes or tracked Reply Zero rows dirty.
pub(crate) fn mark_all_accounts_dirty_on(db: &Connection) -> Result<()> {
    db.execute(
        "INSERT OR IGNORE INTO reply_zero_dirty(account)
         SELECT DISTINCT account FROM mailboxes WHERE account != ''
         UNION
         SELECT DISTINCT account FROM reply_threads WHERE account != ''",
        [],
    )?;
    Ok(())
}

impl Archive {
    /// True when any account has pending Reply Zero dirty work from identity,
    /// mailbox-role, or `include_cc` changes. Safe on read-only connections.
    pub fn reply_zero_has_dirty(&self) -> Result<bool> {
        Ok(self
            .connection
            .prepare_cached("SELECT EXISTS(SELECT 1 FROM reply_zero_dirty)")?
            .query_row([], |row| row.get(0))?)
    }

    /// Recompute Reply Zero threads for any accounts marked dirty by identity,
    /// mailbox-role, or `include_cc` setting changes. Returns immediately with
    /// `Ok(0)` when no accounts are dirty.
    pub fn reply_zero_sync_dirty(&mut self) -> Result<usize> {
        let dirty: Vec<String> = {
            let mut stmt = self
                .connection
                .prepare_cached("SELECT account FROM reply_zero_dirty ORDER BY account")?;
            stmt.query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?
        };
        if dirty.is_empty() {
            return Ok(0);
        }
        let transaction = self.connection.transaction()?;
        let settings = load_settings(&transaction)?;
        let scan_limit = DEFAULT_REBUILD_LIMIT.saturating_mul(6).max(200) as i64;
        let sql = format!(
            "SELECT {} FROM messages m
             WHERE m.account=?1
               AND EXISTS(SELECT 1 FROM occurrences o JOIN mailboxes b ON b.id=o.mailbox_id
                   WHERE o.message_id=m.id AND b.active=1 AND {NON_EXCLUDED_MAILBOX})
             ORDER BY m.date DESC,m.id DESC LIMIT ?2",
            crate::thread_graph::KEY
        );
        let now_secs = now_unix_secs();
        let mut own_cache = HashMap::new();
        let mut total = 0usize;
        for account in &dirty {
            let mut targets = Vec::new();
            let mut seen = HashSet::new();
            {
                let mut stmt = transaction.prepare(&sql)?;
                for row in
                    stmt.query_map(params![account, scan_limit], |r| r.get::<_, String>(0))?
                {
                    let thread_ref = row?;
                    if seen.insert(thread_ref.clone()) {
                        targets.push(thread_ref);
                        if targets.len() >= DEFAULT_REBUILD_LIMIT {
                            break;
                        }
                    }
                }
            }
            {
                let mut stmt =
                    transaction.prepare("SELECT thread_ref FROM reply_threads WHERE account=?1")?;
                for row in stmt.query_map([account], |r| r.get::<_, String>(0))? {
                    let thread_ref = row?;
                    if seen.insert(thread_ref.clone()) {
                        targets.push(thread_ref);
                    }
                }
            }
            for thread_ref in &targets {
                recompute_thread_on(
                    &transaction,
                    account,
                    thread_ref,
                    &settings,
                    &mut own_cache,
                    now_secs,
                )?;
            }
            transaction.execute("DELETE FROM reply_zero_dirty WHERE account=?1", [account])?;
            total += targets.len();
        }
        transaction.commit()?;
        Ok(total)
    }
}
