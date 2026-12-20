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
    pub next_link: Option<String>,
    pub resyncing: bool,
}

#[derive(Clone)]
pub struct GraphEmailHandle {
    pub uid: u32,
    pub message: Option<MessageId>,
    pub change_key: Option<String>,
}

pub struct GraphObservation {
    pub remote: String,
    pub message: MessageId,
    pub uid: u32,
    pub seen: bool,
    pub flagged: bool,
    pub keywords: Vec<String>,
    pub is_draft: Option<bool>,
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

#[derive(Clone, Debug)]
pub struct GraphDraftCleanup {
    pub id: i64,
    pub remote: String,
    pub draft_id: String,
}

impl Archive {
    pub fn invalidate_graph(&self, account: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE graph_folders SET delta_link=NULL WHERE account=?1",
            [account],
        )?;
        self.connection.execute(
            "DELETE FROM graph_folder_cursors WHERE mailbox IN
             (SELECT mailbox FROM graph_folders WHERE account=?1)",
            [account],
        )?;
        self.connection.execute(
            "DELETE FROM graph_resync_seen WHERE mailbox IN
             (SELECT mailbox FROM graph_folders WHERE account=?1)",
            [account],
        )?;
        Ok(())
    }

    pub fn clear_graph_delta(&self, account: &str, remote_folder: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE graph_folders SET delta_link=NULL WHERE account=?1 AND remote=?2",
            params![account, remote_folder],
        )?;
        self.connection.execute(
            "DELETE FROM graph_folder_cursors WHERE mailbox IN
             (SELECT mailbox FROM graph_folders WHERE account=?1 AND remote=?2)",
            params![account, remote_folder],
        )?;
        self.connection.execute(
            "DELETE FROM graph_resync_seen WHERE mailbox IN
             (SELECT mailbox FROM graph_folders WHERE account=?1 AND remote=?2)",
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
            "SELECT f.remote,b.id,b.name,f.delta_link,c.next_link,COALESCE(c.resyncing,0)
             FROM graph_folders f
             JOIN mailboxes b ON b.id=f.mailbox
             LEFT JOIN graph_folder_cursors c ON c.mailbox=f.mailbox
             WHERE f.account=?1 AND b.active=1
             ORDER BY b.id",
        )?;
        q.query_map([account], |r| {
            Ok(GraphFolderState {
                remote: r.get(0)?,
                mailbox: r.get(1)?,
                path: r.get(2)?,
                delta_link: r.get(3)?,
                next_link: r.get(4)?,
                resyncing: r.get::<_, i64>(5)? != 0,
            })
        })?
        .collect::<rusqlite::Result<_>>()
        .map_err(Into::into)
    }

    pub fn begin_graph_resync(&mut self, mailbox: i64) -> Result<()> {
        let tx = self.connection.transaction()?;
        tx.execute("DELETE FROM graph_resync_seen WHERE mailbox=?1", [mailbox])?;
        tx.execute(
            "DELETE FROM graph_folder_cursors WHERE mailbox=?1",
            [mailbox],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn save_graph_page_cursor(
        &mut self,
        mailbox: i64,
        next_link: &str,
        resyncing: bool,
        seen_remotes: &[String],
    ) -> Result<()> {
        let tx = self.connection.transaction()?;
        if resyncing {
            for chunk in seen_remotes.chunks(500) {
                tx.execute(
                    "INSERT OR IGNORE INTO graph_resync_seen(mailbox,remote)
                     SELECT ?1, value FROM json_each(?2)",
                    params![mailbox, serde_json::to_string(chunk)?],
                )?;
            }
        }
        tx.execute(
            "INSERT INTO graph_folder_cursors(mailbox,next_link,resyncing) VALUES(?1,?2,?3)
             ON CONFLICT(mailbox) DO UPDATE SET next_link=excluded.next_link,resyncing=excluded.resyncing",
            params![mailbox, next_link, i64::from(resyncing)],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn finish_graph_folder_delta(
        &mut self,
        account: &str,
        mailbox: i64,
        remote_folder: &str,
        delta_link: &str,
        prune_resync: bool,
        final_seen: &[String],
    ) -> Result<()> {
        let tx = self.connection.transaction()?;
        if prune_resync {
            for chunk in final_seen.chunks(500) {
                tx.execute(
                    "INSERT OR IGNORE INTO graph_resync_seen(mailbox,remote)
                     SELECT ?1, value FROM json_each(?2)",
                    params![mailbox, serde_json::to_string(chunk)?],
                )?;
            }
            tx.execute(
                "DELETE FROM occurrences WHERE mailbox_id=?1
                 AND message_id IN (
                     SELECT id FROM messages
                     WHERE account=?2 AND origin LIKE 'graph:%'
                       AND substr(origin,7) NOT IN (
                           SELECT remote FROM graph_resync_seen WHERE mailbox=?1
                       )
                 )",
                params![mailbox, account],
            )?;
            tx.execute("DELETE FROM graph_resync_seen WHERE mailbox=?1", [mailbox])?;
        }
        tx.execute(
            "DELETE FROM graph_folder_cursors WHERE mailbox=?1",
            [mailbox],
        )?;
        tx.execute(
            "UPDATE graph_folders SET delta_link=?3 WHERE account=?1 AND remote=?2",
            params![account, remote_folder, delta_link],
        )?;
        tx.commit()?;
        Ok(())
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
            "SELECT e.uid,m.id,r.change_key FROM json_each(?2) q
             LEFT JOIN graph_emails e ON e.account=?1 AND e.remote=q.value
             LEFT JOIN messages m ON m.account=?1 AND m.origin='graph:' || q.value
             LEFT JOIN graph_draft_revisions r ON r.account=?1 AND r.remote=q.value
             ORDER BY q.key",
        )?;
        let mut read = || -> rusqlite::Result<Option<Vec<GraphEmailHandle>>> {
            lookup
                .query_map(params![account, ids_json], |r| {
                    let uid: Option<u32> = r.get(0)?;
                    let message = r.get::<_, Option<i64>>(1)?.map(|id| MessageId(id as u64));
                    let change_key: Option<String> = r.get(2)?;
                    Ok(uid.map(|uid| GraphEmailHandle {
                        uid,
                        message,
                        change_key,
                    }))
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
    /// If the draft was discarded or reassigned while the upload was in flight,
    /// or replaced an older Graph remote copy, queue remote cleanup in
    /// `graph_draft_cleanups`.
    pub fn accept_graph_draft_upload(
        &mut self,
        account: &str,
        mailbox: &str,
        uid: u32,
        message_id: &str,
    ) -> Result<bool> {
        self.settle_graph_draft_upload(account, mailbox, uid, message_id, false)
    }

    /// Reconcile an uncertain Graph draft creation discovered via delta sync.
    /// Records `remote_uid` and clears the upload claim, while keeping `dirty=1`
    /// if the local draft has attachments so the next sync finishes uploading
    /// them to the same remote draft without duplicating it.
    pub fn reconcile_graph_draft_upload(
        &mut self,
        account: &str,
        mailbox: &str,
        uid: u32,
        message_id: &str,
    ) -> Result<bool> {
        self.settle_graph_draft_upload(account, mailbox, uid, message_id, true)
    }

    fn settle_graph_draft_upload(
        &mut self,
        account: &str,
        mailbox: &str,
        uid: u32,
        message_id: &str,
        keep_dirty_for_attachments: bool,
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
            "INSERT OR IGNORE INTO graph_draft_cleanups(account,remote,draft_id)
             SELECT d.account,e.remote,d.id
             FROM drafts d
             JOIN graph_emails e ON e.account=d.account AND e.uid=d.remote_uid
             WHERE d.id=?1 AND d.account=?2
               AND d.remote_epoch=0 AND d.remote_uid IS NOT NULL AND d.remote_uid<>?3",
            params![id, account, uid],
        )?;
        let updated = tx.execute(
            "UPDATE drafts
             SET dirty=(updated<>?5 OR (?6<>0 AND COALESCE(json_array_length(attachments_json),0)>0)),
                 remote_mailbox=?3,remote_epoch=0,remote_uid=?4,
                 remote_synced_at=unixepoch(),
                 pending_remote_delete=EXISTS(SELECT 1 FROM graph_draft_cleanups
                     WHERE draft_id=?1 AND state NOT IN ('done'))
             WHERE id=?1 AND account=?2",
            params![
                id,
                account,
                mailbox,
                uid,
                revision,
                i64::from(keep_dirty_for_attachments),
            ],
        )?;
        if updated == 0 {
            tx.execute(
                "INSERT OR IGNORE INTO graph_draft_cleanups(account,remote,draft_id)
                 SELECT ?1,e.remote,?3
                 FROM graph_emails e
                 WHERE e.account=?1 AND e.uid=?2",
                params![account, uid, id],
            )?;
        }
        tx.execute(
            "DELETE FROM draft_uploads WHERE message_id=?1",
            [message_id],
        )?;
        tx.commit()?;
        Ok(true)
    }

    pub fn graph_draft_cleanups(
        &self,
        account: &str,
        limit: u16,
    ) -> Result<Vec<GraphDraftCleanup>> {
        let mut q = self.connection.prepare_cached(
            "SELECT id,remote,draft_id FROM graph_draft_cleanups
             WHERE account=?1 AND state IN ('queued','unknown')
             ORDER BY id LIMIT ?2",
        )?;
        q.query_map(params![account, limit], |r| {
            Ok(GraphDraftCleanup {
                id: r.get(0)?,
                remote: r.get(1)?,
                draft_id: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()
        .map_err(Into::into)
    }

    pub fn claim_graph_draft_cleanup(&self, id: i64) -> Result<bool> {
        Ok(self.connection.execute(
            "UPDATE graph_draft_cleanups SET state='unknown' WHERE id=?1 AND state IN ('queued','unknown')",
            [id],
        )? == 1)
    }

    pub fn requeue_graph_draft_cleanup(&self, id: i64) -> Result<()> {
        self.connection.execute(
            "UPDATE graph_draft_cleanups SET state='queued' WHERE id=?1 AND state='unknown'",
            [id],
        )?;
        Ok(())
    }

    pub fn finish_graph_draft_cleanup(&mut self, id: i64, state: &str) -> Result<()> {
        let tx = self.connection.transaction()?;
        tx.execute(
            "UPDATE graph_draft_cleanups SET state=?2 WHERE id=?1",
            params![id, state],
        )?;
        tx.execute(
            "UPDATE drafts SET pending_remote_delete=EXISTS(SELECT 1 FROM graph_draft_cleanups
                 WHERE draft_id=drafts.id AND state<>'done')
             WHERE id=(SELECT draft_id FROM graph_draft_cleanups WHERE id=?1)",
            [id],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn record_graph_draft_change_key(
        &self,
        account: &str,
        remote: &str,
        change_key: Option<&str>,
        needs_refresh: bool,
    ) -> Result<()> {
        self.connection.execute(
            "INSERT INTO graph_draft_revisions(account,remote,change_key,needs_refresh)
             VALUES(?1,?2,?3,?4)
             ON CONFLICT(account,remote) DO UPDATE SET
                 change_key=excluded.change_key,
                 needs_refresh=excluded.needs_refresh",
            params![account, remote, change_key, i64::from(needs_refresh)],
        )?;
        Ok(())
    }

    /// Update the cached MIME blob and body of an existing Graph draft whose
    /// remote content changed in Outlook, and flag it for clean composer refresh.
    pub fn refresh_graph_draft_content(
        &mut self,
        account: &str,
        remote: &str,
        message_id: MessageId,
        mut raw: crate::StoredMime,
        change_key: Option<&str>,
    ) -> Result<()> {
        let text = crate::display_text(&mut raw.parsed);
        let snippet: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let snippet: String = snippet.chars().take(200).collect();
        let subject = raw.parsed.subject.as_deref().unwrap_or("(No subject)");
        let tx = self.connection.transaction()?;
        tx.execute(
            "UPDATE messages SET blob=?2,subject=?3,snippet=?4,attachments=?5
             WHERE id=?1 AND account=?6",
            params![
                message_id.0 as i64,
                raw.hash,
                subject,
                snippet,
                raw.attachments,
                account
            ],
        )?;
        tx.execute(
            "UPDATE bodies SET text=?2,html=?3 WHERE message_id=?1",
            params![message_id.0 as i64, text, raw.parsed.html_body],
        )?;
        tx.execute(
            "INSERT INTO graph_draft_revisions(account,remote,change_key,needs_refresh)
             VALUES(?1,?2,?3,1)
             ON CONFLICT(account,remote) DO UPDATE SET
                 change_key=excluded.change_key,
                 needs_refresh=1",
            params![account, remote, change_key],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Find the next synced Graph draft in `mailbox` whose remote content was
    /// updated since import and needs refreshing into the local composer row.
    pub fn refreshable_graph_draft(
        &self,
        account: &str,
        folder: &str,
        mailbox: i64,
        after: u32,
    ) -> Result<Option<crate::RemoteDraftSource>> {
        self.connection
            .query_row(
                "SELECT o.uid,m.blob,b.text,NULL
                 FROM occurrences o
                 JOIN messages m ON m.id=o.message_id
                 JOIN bodies b ON b.message_id=m.id
                 JOIN graph_emails e ON e.account=?1 AND e.uid=o.uid
                 JOIN graph_draft_revisions r ON r.account=?1 AND r.remote=e.remote AND r.needs_refresh=1
                 JOIN drafts d ON d.account=?1 AND d.remote_mailbox=?2 AND d.remote_epoch=0 AND d.remote_uid=o.uid
                 WHERE o.mailbox_id=?3 AND o.epoch=0 AND o.uid>?4
                   AND NOT EXISTS(SELECT 1 FROM graph_draft_cleanups c WHERE c.account=?1 AND c.remote=e.remote AND c.state<>'done')
                 ORDER BY o.uid LIMIT 1",
                params![account, folder, mailbox, after],
                |r| {
                    Ok(crate::RemoteDraftSource {
                        uid: r.get(0)?,
                        blob: r.get(1)?,
                        body: r.get(2)?,
                        upload: r.get(3)?,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    /// Refresh an already-imported Graph draft with newer Outlook content when
    /// the local composer row is clean (`dirty=0`), while preserving dirty local
    /// edits untouched.
    pub fn apply_graph_draft_refresh(
        &mut self,
        account: &str,
        folder: &str,
        uid: u32,
        fresh: &crate::Draft,
    ) -> Result<()> {
        fresh.validate_attachments()?;
        fresh.validate_identity()?;
        let tx = self.connection.transaction()?;
        let existing: Option<(String, bool)> = tx
            .query_row(
                "SELECT id, dirty FROM drafts
                 WHERE account=?1 AND remote_mailbox=?2 AND remote_epoch=0 AND remote_uid=?3",
                params![account, folder, uid],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((id, false)) = existing {
            tx.execute(
                "UPDATE drafts
                 SET recipients=?2,cc=?3,bcc=?4,subject=?5,body=?6,reply_id=?7,
                     references_json=?8,attachments_json=?9,identity_json=?10,
                     dirty=0,remote_synced_at=unixepoch()
                 WHERE id=?1 AND account=?11 AND dirty=0",
                params![
                    id,
                    fresh.recipients,
                    fresh.cc,
                    fresh.bcc,
                    fresh.subject,
                    fresh.body,
                    fresh.reply_id,
                    serde_json::to_string(&fresh.references)?,
                    serde_json::to_string(&fresh.attachments)?,
                    fresh
                        .identity
                        .as_ref()
                        .map(serde_json::to_string)
                        .transpose()?,
                    account,
                ],
            )?;
        }
        tx.execute(
            "UPDATE graph_draft_revisions SET needs_refresh=0
             WHERE account=?1 AND remote=(SELECT remote FROM graph_emails WHERE account=?1 AND uid=?2)",
            params![account, uid],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Find the next synced Graph draft in `mailbox` that has not yet been
    /// imported into the editable `drafts` table (and is not pending cleanup).
    pub fn unimported_graph_draft(
        &self,
        account: &str,
        folder: &str,
        mailbox: i64,
        after: u32,
    ) -> Result<Option<crate::RemoteDraftSource>> {
        self.connection
            .query_row(
                "SELECT o.uid,m.blob,b.text,(
                    SELECT u.message_id FROM draft_uploads u WHERE u.account=?1 AND u.mailbox=?2
                      AND u.message_id=m.rfc_id AND 1=(SELECT COUNT(*) FROM occurrences p
                        JOIN messages n ON n.id=p.message_id WHERE p.mailbox_id=?3
                        AND p.epoch=0 AND n.rfc_id=u.message_id))
                 FROM occurrences o
                 JOIN messages m ON m.id=o.message_id
                 JOIN bodies b ON b.message_id=m.id
                 LEFT JOIN graph_emails e ON e.account=?1 AND e.uid=o.uid
                 LEFT JOIN graph_draft_flags f ON f.account=?1 AND f.remote=e.remote
                 WHERE o.mailbox_id=?3 AND o.epoch=0 AND o.uid>?4
                   AND COALESCE(f.is_draft, 1)<>0
                   AND NOT EXISTS(SELECT 1 FROM drafts WHERE account=?1 AND remote_mailbox=?2 AND remote_epoch=0 AND remote_uid=o.uid)
                   AND NOT EXISTS(SELECT 1 FROM expunge_operations WHERE account=?1 AND mailbox=?2 AND epoch=0 AND uid=o.uid AND state<>'dismissed')
                   AND NOT EXISTS(SELECT 1 FROM graph_draft_cleanups c WHERE c.account=?1 AND c.remote=e.remote AND c.state<>'done')
                 ORDER BY o.uid LIMIT 1",
                params![account, folder, mailbox, after],
                |r| {
                    Ok(crate::RemoteDraftSource {
                        uid: r.get(0)?,
                        blob: r.get(1)?,
                        body: r.get(2)?,
                        upload: r.get(3)?,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    /// Retire clean local drafts whose remote copy no longer exists in the
    /// synced Graph Drafts folder. Clears `remote_uid` before deleting so the
    /// cleanup trigger does not re-queue server deletion.
    pub fn retire_missing_graph_drafts(
        &mut self,
        account: &str,
        folder: &str,
        mailbox: i64,
    ) -> Result<()> {
        let tx = self.connection.transaction()?;
        tx.execute(
            "UPDATE drafts
             SET remote_uid=NULL
             WHERE account=?1 AND remote_mailbox=?2 AND remote_epoch=0
               AND remote_uid IS NOT NULL
               AND NOT EXISTS(
                   SELECT 1 FROM occurrences o
                   WHERE o.mailbox_id=?3 AND o.epoch=0 AND o.uid=drafts.remote_uid
               )",
            params![account, folder, mailbox],
        )?;
        tx.execute(
            "DELETE FROM drafts
             WHERE account=?1 AND remote_mailbox=?2 AND remote_epoch=0
               AND remote_uid IS NULL AND dirty=0",
            params![account, folder],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Release stale uncertain `draft_uploads` claims for `(account, folder)`
    /// after a completed Drafts delta sync showed the message was never created
    /// on the server.
    pub fn reconcile_missing_graph_draft_uploads(
        &self,
        account: &str,
        folder: &str,
        mailbox: i64,
    ) -> Result<()> {
        self.connection.execute(
            "DELETE FROM draft_uploads
             WHERE account=?1 AND mailbox=?2 AND state<>'unsupported'
               AND NOT EXISTS(
                   SELECT 1 FROM occurrences o
                   JOIN messages m ON m.id=o.message_id
                   WHERE o.mailbox_id=?3 AND o.epoch=0 AND m.rfc_id=draft_uploads.message_id
               )",
            params![account, folder, mailbox],
        )?;
        Ok(())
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
            remote,
            message,
            uid,
            seen,
            flagged,
            keywords,
            is_draft,
        } in observations
        {
            let keywords = crate::keywords::normalize(keywords)?;
            let id = message.0 as i64;
            if let Some(is_draft) = is_draft {
                tx.prepare_cached(
                    "INSERT INTO graph_draft_flags(account,remote,is_draft) VALUES(?1,?2,?3)
                     ON CONFLICT(account,remote) DO UPDATE SET is_draft=excluded.is_draft",
                )?
                .execute(params![account, remote, i64::from(*is_draft)])?;
            }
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
