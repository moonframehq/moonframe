use {
    crate::{Archive, Error, Result},
    moonmail_core::{MailboxRole, MessageId},
    rusqlite::{OptionalExtension, params},
};

pub struct GraphFolder {
    pub remote: String,
    pub path: String,
    pub role: Option<MailboxRole>,
}

#[derive(Clone, Debug)]
pub struct GraphFolderState {
    pub remote: String,
    pub mailbox: i64,
    pub path: String,
    pub delta_link: Option<String>,
}

#[derive(Clone, Copy)]
pub struct GraphEmailHandle {
    pub uid: u32,
    pub message: Option<MessageId>,
}

pub struct GraphObservation {
    pub message: MessageId,
    pub uid: u32,
    pub seen: bool,
    pub flagged: bool,
    pub keywords: Vec<String>,
}

pub struct GraphFlag {
    pub id: i64,
    mailbox: i64,
    uid: u32,
    pub remote: String,
    pub kind: String,
    pub value: bool,
}

#[derive(Clone)]
pub struct GraphDeletion {
    pub id: i64,
    pub email: String,
    pub folder: String,
    pub role: String,
    pub mailbox: Option<i64>,
    pub user_role: bool,
}

impl Archive {
    pub fn invalidate_graph(&self, account: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE graph_folders SET delta_link=NULL WHERE account=?1",
            [account],
        )?;
        Ok(())
    }

    pub fn clear_graph_delta(&self, account: &str, remote_folder: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE graph_folders SET delta_link=NULL WHERE account=?1 AND remote=?2",
            params![account, remote_folder],
        )?;
        Ok(())
    }

    pub fn is_graph_folder(&self, mailbox: i64) -> Result<bool> {
        Ok(self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM graph_folders WHERE mailbox=?1)",
            [mailbox],
            |r| r.get(0),
        )?)
    }

    /// Replace a complete Graph folder namespace while preserving stable local
    /// mailbox IDs and persisted per-folder delta links across renames.
    pub fn graph_folders(&mut self, account: &str, folders: &[GraphFolder]) -> Result<()> {
        let tx = self.connection.transaction()?;
        tx.execute("UPDATE mailboxes SET active=0 WHERE account=?1", [account])?;
        tx.execute(
            "UPDATE mailboxes SET name=char(0)||'graph-'||id
             WHERE id IN (SELECT mailbox FROM graph_folders WHERE account=?1)",
            [account],
        )?;
        for folder in folders {
            let existing: Option<i64> = tx
                .query_row(
                    "SELECT mailbox FROM graph_folders WHERE account=?1 AND remote=?2",
                    params![account, folder.remote],
                    |r| r.get(0),
                )
                .optional()?;
            let id = if let Some(id) = existing {
                tx.execute(
                    "UPDATE mailboxes SET name=?2 WHERE id=?1",
                    params![id, folder.path],
                )?;
                id
            } else {
                let id = tx.query_row(
                    "INSERT INTO mailboxes(account,name) VALUES(?1,?2)
                     ON CONFLICT(account,name) DO UPDATE SET active=1 RETURNING id",
                    params![account, folder.path],
                    |r| r.get::<_, i64>(0),
                )?;
                tx.execute(
                    "INSERT INTO graph_folders(mailbox,account,remote) VALUES(?1,?2,?3)
                     ON CONFLICT(mailbox) DO UPDATE SET account=excluded.account,remote=excluded.remote",
                    params![id, account, folder.remote],
                )?;
                id
            };
            tx.execute(
                "UPDATE mailboxes SET active=1,selectable=1,epoch=0,delimiter='/',server_role=?2
                 WHERE id=?1",
                params![id, folder.role.map(MailboxRole::as_str)],
            )?;
        }
        tx.execute(
            "DELETE FROM occurrences WHERE mailbox_id IN
             (SELECT id FROM mailboxes WHERE account=?1 AND (active=0 OR occurrences.epoch<>0))",
            [account],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn graph_folder_map(&self, account: &str) -> Result<Vec<GraphFolderState>> {
        let mut q = self.connection.prepare(
            "SELECT f.remote,b.id,b.name,f.delta_link
             FROM graph_folders f JOIN mailboxes b ON b.id=f.mailbox
             WHERE f.account=?1 AND b.active=1
             ORDER BY b.id",
        )?;
        q.query_map([account], |r| {
            Ok(GraphFolderState {
                remote: r.get(0)?,
                mailbox: r.get(1)?,
                path: r.get(2)?,
                delta_link: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()
        .map_err(Into::into)
    }

    /// Resolve a batch of Graph ImmutableIds in input order, allocating stable
    /// local journal UIDs only for previously unseen remote IDs.
    pub fn graph_email_handles(
        &mut self,
        account: &str,
        ids: &[&str],
    ) -> Result<Vec<GraphEmailHandle>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let ids_json = serde_json::to_string(ids)?;
        let mut lookup = self.connection.prepare_cached(
            "SELECT e.uid,m.id FROM json_each(?2) q
             LEFT JOIN graph_emails e ON e.account=?1 AND e.remote=q.value
             LEFT JOIN messages m ON m.account=?1 AND m.origin='graph:' || q.value
             ORDER BY q.key",
        )?;
        let mut read = || -> rusqlite::Result<Option<Vec<GraphEmailHandle>>> {
            lookup
                .query_map(params![account, ids_json], |r| {
                    let uid: Option<u32> = r.get(0)?;
                    let message = r.get::<_, Option<i64>>(1)?.map(|id| MessageId(id as u64));
                    Ok(uid.map(|uid| GraphEmailHandle { uid, message }))
                })?
                .collect()
        };
        if let Some(known) = read()? {
            return Ok(known);
        }
        self.connection
            .prepare_cached(
                "INSERT INTO graph_emails(account,remote) SELECT ?1,q.value FROM json_each(?2) q
                 WHERE NOT EXISTS(SELECT 1 FROM graph_emails e WHERE e.account=?1 AND e.remote=q.value)
                 ON CONFLICT(account,remote) DO NOTHING",
            )?
            .execute(params![account, ids_json])?;
        read()?.ok_or(Error::Invalid("Missing Graph email handle"))
    }

    pub fn graph_uid(&self, account: &str, id: &str) -> Result<u32> {
        if let Some(uid) = self
            .connection
            .query_row(
                "SELECT uid FROM graph_emails WHERE account=?1 AND remote=?2",
                params![account, id],
                |r| r.get(0),
            )
            .optional()?
        {
            return Ok(uid);
        }
        Ok(self.connection.query_row(
            "INSERT INTO graph_emails(account,remote) VALUES(?1,?2)
             ON CONFLICT(account,remote) DO UPDATE SET remote=excluded.remote RETURNING uid",
            params![account, id],
            |r| r.get(0),
        )?)
    }

    pub fn graph_remote(&self, account: &str, uid: u32) -> Result<String> {
        Ok(self.connection.query_row(
            "SELECT remote FROM graph_emails WHERE account=?1 AND uid=?2",
            params![account, uid],
            |r| r.get(0),
        )?)
    }

    pub fn graph_draft_remote(&self, account: &str, draft_id: &str) -> Result<Option<String>> {
        self.connection
            .query_row(
                "SELECT e.remote FROM drafts d
                 JOIN graph_emails e ON e.account=d.account AND e.uid=d.remote_uid
                 WHERE d.account=?1 AND d.id=?2 AND d.remote_epoch=0 AND d.remote_uid IS NOT NULL",
                params![account, draft_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(Into::into)
    }

    /// Record a completed Graph draft create/update without inserting an
    /// `epoch=0` IMAP expunge row (Graph updates drafts in place by ImmutableId).
    pub fn accept_graph_draft_upload(
        &mut self,
        account: &str,
        mailbox: &str,
        uid: u32,
        message_id: &str,
    ) -> Result<bool> {
        let tx = self.connection.transaction()?;
        let Some((id, revision)): Option<(String, i64)> = tx
            .query_row(
                "SELECT draft_id,revision FROM draft_uploads
                 WHERE account=?1 AND mailbox=?2 AND message_id=?3",
                params![account, mailbox, message_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
        else {
            return Ok(false);
        };
        tx.execute(
            "UPDATE drafts
             SET dirty=(updated<>?5),remote_mailbox=?3,remote_epoch=0,remote_uid=?4,
                 remote_synced_at=unixepoch(),pending_remote_delete=0
             WHERE id=?1 AND account=?2",
            params![id, account, mailbox, uid, revision],
        )?;
        tx.execute(
            "DELETE FROM draft_uploads WHERE message_id=?1",
            [message_id],
        )?;
        tx.commit()?;
        Ok(true)
    }

    pub fn graph_message(&self, account: &str, id: &str) -> Result<Option<MessageId>> {
        self.connection
            .query_row(
                "SELECT id FROM messages WHERE account=?1 AND origin='graph:'||?2",
                params![account, id],
                |r| Ok(MessageId(r.get::<_, i64>(0)? as u64)),
            )
            .optional()
            .map_err(Into::into)
    }

    /// Commit a Graph folder delta (or full resync) atomically alongside the
    /// folder's new `delta_link`. Because Graph messages live in a single folder
    /// and retain their ImmutableId across moves, observing a message in
    /// `mailbox` also retires stale occurrences in other folders of the account.
    #[allow(clippy::too_many_arguments)]
    pub fn observe_graph_folder_delta(
        &mut self,
        account: &str,
        mailbox: i64,
        remote_folder: &str,
        observations: &[GraphObservation],
        removed_remotes: &[String],
        delta_link: Option<&str>,
        full_seen: Option<&[String]>,
    ) -> Result<()> {
        if let Some(ids) = full_seen {
            self.connection.execute_batch(
                "CREATE TEMP TABLE IF NOT EXISTS graph_inventory(id TEXT PRIMARY KEY);
                 DELETE FROM graph_inventory;",
            )?;
            for chunk in ids.chunks(500) {
                self.connection.execute(
                    "INSERT OR IGNORE INTO graph_inventory SELECT value FROM json_each(?1)",
                    [serde_json::to_string(chunk)?],
                )?;
            }
        }
        let tx = self.connection.transaction()?;
        for GraphObservation {
            message,
            uid,
            seen,
            flagged,
            keywords,
        } in observations
        {
            let keywords = crate::keywords::normalize(keywords)?;
            let id = message.0 as i64;
            tx.prepare_cached(
                "DELETE FROM occurrences WHERE message_id=?1 AND mailbox_id<>?2
                 AND mailbox_id IN (SELECT mailbox FROM graph_folders WHERE account=?3)",
            )?
            .execute(params![id, mailbox, account])?;
            let new = tx
                .prepare_cached("INSERT OR IGNORE INTO occurrences VALUES(?1,?2,0,?3,?4,?5)")?
                .execute(params![mailbox, id, uid, seen, flagged])?;
            tx.prepare_cached(
                "UPDATE occurrences SET
                 seen=coalesce((SELECT value FROM flag_operations WHERE mailbox_id=?1 AND epoch=0 AND uid=occurrences.uid AND kind='seen'),?3),
                 flagged=coalesce((SELECT value FROM flag_operations WHERE mailbox_id=?1 AND epoch=0 AND uid=occurrences.uid AND kind='flagged'),?4)
                 WHERE mailbox_id=?1 AND message_id=?2",
            )?
            .execute(params![mailbox, id, seen, flagged])?;
            crate::keywords::replace_observed(&tx, mailbox, id, &keywords)?;
            if new > 0 {
                crate::rules::on_entry(&tx, mailbox, MessageId(id as u64))?;
            }
        }
        for remote in removed_remotes {
            tx.prepare_cached(
                "DELETE FROM occurrences WHERE mailbox_id=?1
                 AND message_id=(SELECT id FROM messages WHERE account=?2 AND origin='graph:'||?3)",
            )?
            .execute(params![mailbox, account, remote])?;
        }
        if full_seen.is_some() {
            tx.execute(
                "DELETE FROM occurrences WHERE mailbox_id=?1
                 AND message_id IN (
                     SELECT id FROM messages
                     WHERE account=?2 AND origin LIKE 'graph:%'
                       AND substr(origin,7) NOT IN (SELECT id FROM graph_inventory)
                 )",
                params![mailbox, account],
            )?;
        }
        if let Some(link) = delta_link {
            tx.execute(
                "UPDATE graph_folders SET delta_link=?3 WHERE account=?1 AND remote=?2",
                params![account, remote_folder, link],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Read a bounded page of durable Graph flag intents in journal order.
    pub fn graph_flags(&self, account: &str, after: i64, limit: u16) -> Result<Vec<GraphFlag>> {
        let mut query = self.connection.prepare_cached(
            "SELECT f.id,f.mailbox_id,f.uid,e.remote,f.kind,f.value
             FROM flag_operations f JOIN mailboxes b ON b.id=f.mailbox_id
             JOIN graph_emails e ON e.uid=f.uid AND e.account=b.account
             WHERE f.id>?1 AND f.epoch=0 AND b.account=?2 ORDER BY f.id LIMIT ?3",
        )?;
        query
            .query_map(params![after, account, limit], |r| {
                Ok(GraphFlag {
                    id: r.get(0)?,
                    mailbox: r.get(1)?,
                    uid: r.get(2)?,
                    remote: r.get(3)?,
                    kind: r.get(4)?,
                    value: r.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()
            .map_err(Into::into)
    }

    pub fn acknowledge_graph_flags(&mut self, flags: &[&GraphFlag]) -> Result<()> {
        let tx = self.connection.transaction()?;
        {
            let mut delete = tx.prepare_cached(
                "DELETE FROM flag_operations WHERE id=?1 AND mailbox_id=?2 AND epoch=0
                 AND uid=?3 AND kind=?4 AND value=?5",
            )?;
            for f in flags {
                delete.execute(params![f.id, f.mailbox, f.uid, f.kind, f.value])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn claim_graph_deletions(&mut self, page: &[GraphDeletion]) -> Result<Vec<bool>> {
        let tx = self.connection.transaction()?;
        let claimed = {
            let mut q = tx.prepare_cached(
                "UPDATE expunge_operations SET state='unknown' WHERE id=?1 AND epoch=0 AND state='queued'",
            )?;
            page.iter()
                .map(|op| q.execute([op.id]).map(|n| n == 1))
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        tx.commit()?;
        Ok(claimed)
    }

    pub fn graph_deletions(&self, account: &str, limit: u16) -> Result<Vec<GraphDeletion>> {
        let mut q = self.connection.prepare_cached(
            "SELECT d.id,e.remote,d.remote_folder,d.confirmed_role,b.id,b.user_role IS NOT NULL
             FROM expunge_operations d JOIN graph_emails e ON e.account=d.account AND e.uid=d.uid
             LEFT JOIN graph_folders f ON f.account=d.account AND f.remote=d.remote_folder
             LEFT JOIN mailboxes b ON b.id=f.mailbox AND b.active AND b.epoch=0
             WHERE d.account=?1 AND d.epoch=0 AND d.state='queued' AND (d.remote_folder,d.confirmed_role)=(
                SELECT remote_folder,confirmed_role FROM expunge_operations
                WHERE account=?1 AND epoch=0 AND state='queued' ORDER BY id LIMIT 1)
             ORDER BY d.id LIMIT ?2",
        )?;
        q.query_map(params![account, limit], |r| {
            Ok(GraphDeletion {
                id: r.get(0)?,
                email: r.get(1)?,
                folder: r.get(2)?,
                role: r.get(3)?,
                mailbox: r.get(4)?,
                user_role: r.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()
        .map_err(Into::into)
    }
}
