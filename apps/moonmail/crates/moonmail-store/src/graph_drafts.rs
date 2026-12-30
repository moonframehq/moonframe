use {
    crate::{
        Archive, DeletionState, Draft, GraphDraftCleanup, RemoteDraftSource, Result, StoredMime,
        archive::canonical_address, display_text,
    },
    moonmail_core::{MessageId, ReplyAddresses},
    rusqlite::{OptionalExtension, params},
};

impl Archive {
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

    pub fn finish_graph_draft_cleanup(&mut self, id: i64, state: DeletionState) -> Result<()> {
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

    /// Update the cached MIME blob, derived message metadata, address rows,
    /// bodies, thread graph, and search `changes` journal for an existing Graph
    /// draft whose remote content changed in Outlook, and flag it for clean
    /// composer refresh.
    pub fn refresh_graph_draft_content(
        &mut self,
        account: &str,
        remote: &str,
        message_id: MessageId,
        raw: StoredMime,
        change_key: Option<&str>,
    ) -> Result<()> {
        let StoredMime {
            mut parsed,
            hash,
            attachments,
            list,
            subscription: _,
        } = raw;
        let text = display_text(&mut parsed);
        let snippet = text
            .split_whitespace()
            .flat_map(|word| std::iter::once(' ').chain(word.chars()))
            .skip(1)
            .take(180)
            .collect::<String>();
        let subject = parsed.subject.as_deref().unwrap_or("(No subject)");
        let sender = parsed
            .from
            .first()
            .map(|s| s.name.as_deref().unwrap_or(&s.address))
            .unwrap_or("Unknown sender");
        let address = parsed
            .from
            .first()
            .map(|s| s.address.as_str())
            .unwrap_or_default();
        let recipients = parsed
            .to
            .iter()
            .map(|r| r.address.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let origin = format!("graph:{remote}");
        let thread_key = parsed
            .references
            .first()
            .or(parsed.in_reply_to.as_ref())
            .or(parsed.message_id.as_ref())
            .map(String::as_str)
            .unwrap_or(&origin);
        let references_json = serde_json::to_string(&parsed.references)?;
        let reply_addresses_json = serde_json::to_string(&ReplyAddresses::from(&parsed))?;
        let id = message_id.0 as i64;

        let tx = self.connection.transaction()?;
        let updated = tx.execute(
            "UPDATE messages
             SET blob=?2,subject=?3,sender=?4,address=?5,recipients=?6,
                 date=COALESCE(?7,date),snippet=?8,rfc_id=?9,thread_key=?10,
                 references_json=?11,in_reply_to=?12,reply_addresses_json=?13,
                 header_date=?7,attachments=?14
             WHERE id=?1 AND account=?15",
            params![
                id,
                hash,
                subject,
                sender,
                address,
                recipients,
                parsed.date,
                snippet,
                parsed.message_id,
                thread_key,
                references_json,
                parsed.in_reply_to,
                reply_addresses_json,
                attachments,
                account,
            ],
        )?;
        if updated > 0 {
            tx.execute(
                "UPDATE bodies SET text=?2,html=?3 WHERE message_id=?1",
                params![id, text, parsed.html_body],
            )?;
            tx.execute("DELETE FROM addresses WHERE message_id=?1", [id])?;
            for (role, addresses) in [
                ("from", &parsed.from),
                ("to", &parsed.to),
                ("cc", &parsed.cc),
            ] {
                for addr in addresses {
                    tx.execute(
                        "INSERT OR IGNORE INTO addresses VALUES (?1,?2,?3)",
                        params![id, role, canonical_address(&addr.address)],
                    )?;
                }
            }
            if list.is_some() {
                crate::lists::record(&tx, id, list.as_ref())?;
            } else {
                tx.execute("DELETE FROM message_lists WHERE message_id=?1", [id])?;
            }
            crate::thread_graph::update(&tx, id)?;
            tx.execute("INSERT INTO changes(message_id) VALUES (?1)", [id])?;
        }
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
    ) -> Result<Option<RemoteDraftSource>> {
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
                    Ok(RemoteDraftSource {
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
        fresh: &Draft,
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
    ) -> Result<Option<RemoteDraftSource>> {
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
                    Ok(RemoteDraftSource {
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
}
