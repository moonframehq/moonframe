//! Durable Gmail REST draft bindings and deletion journal helpers.
use {
    crate::{Archive, Draft, Result},
    rusqlite::{OptionalExtension, params},
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GmailRestDraftBinding {
    pub draft_id: String,
    pub remote_draft_id: String,
    pub remote_message_id: String,
    pub dirty: bool,
}

impl Archive {
    pub fn gmail_rest_draft_bindings(&self, account: &str) -> Result<Vec<GmailRestDraftBinding>> {
        let mut q = self.connection.prepare_cached(
            "SELECT g.draft_id, g.remote_draft_id, g.remote_message_id, d.dirty
             FROM gmail_rest_drafts g
             JOIN drafts d ON d.id=g.draft_id AND d.account=g.account
             WHERE g.account=?1",
        )?;
        q.query_map([account], |r| {
            Ok(GmailRestDraftBinding {
                draft_id: r.get(0)?,
                remote_draft_id: r.get(1)?,
                remote_message_id: r.get(2)?,
                dirty: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()
        .map_err(Into::into)
    }

    pub fn gmail_rest_draft_binding(
        &self,
        account: &str,
        draft_id: &str,
    ) -> Result<Option<String>> {
        self.connection
            .prepare_cached(
                "SELECT remote_draft_id FROM gmail_rest_drafts WHERE account=?1 AND draft_id=?2",
            )?
            .query_row(params![account, draft_id], |r| r.get(0))
            .optional()
            .map_err(Into::into)
    }

    /// Atomically re-verify draft eligibility (revision, dirty flag, no
    /// redirect/quote, and encryption disabled) and persist an in-flight upload
    /// record in `draft_uploads` BEFORE contacting Gmail. Returns `false` if the
    /// user edited, encrypted, or discarded the draft while MIME was built.
    pub fn claim_gmail_rest_draft_upload(
        &self,
        draft: &Draft,
        revision: i64,
        message_id: &str,
    ) -> Result<bool> {
        Ok(self.connection.execute(
            "INSERT OR IGNORE INTO draft_uploads(draft_id, account, mailbox, revision, message_id, subject)
             SELECT id, account, 'DRAFT', updated, ?3, subject
             FROM drafts
             WHERE id=?1
               AND account=?4
               AND updated=?2
               AND dirty
               AND redirect_json IS NULL
               AND quote_blob IS NULL
               AND COALESCE(json_extract(protection_json, '$.encrypt'), 0) = 0",
            params![draft.id, revision, message_id, draft.account],
        )? == 1)
    }

    pub fn gmail_rest_pending_draft_uploads(&self, account: &str) -> Result<Vec<(String, String)>> {
        let mut q = self.connection.prepare_cached(
            "SELECT draft_id, message_id FROM draft_uploads
             WHERE account=?1 AND mailbox='DRAFT' AND state='unknown'",
        )?;
        q.query_map([account], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()
            .map_err(Into::into)
    }

    /// Reconcile a claimed upload (either immediately after `create_draft` /
    /// `update_draft` returns, or on the next sync when an interrupted upload is
    /// matched by its RFC 5322 `Message-ID` on Gmail). Keeps the draft dirty if
    /// a newer composer edit bumped `updated`, and queues a remote deletion if
    /// the local draft was discarded mid-upload.
    pub fn accept_gmail_rest_draft_upload(
        &mut self,
        account: &str,
        message_id: &str,
        remote_draft_id: &str,
        remote_message_id: &str,
    ) -> Result<bool> {
        let tx = self.connection.transaction()?;
        let Some((draft_id, revision)): Option<(String, i64)> = tx
            .query_row(
                "SELECT draft_id, revision FROM draft_uploads
                 WHERE account=?1 AND mailbox='DRAFT' AND message_id=?2",
                params![account, message_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
        else {
            return Ok(false);
        };
        let updated = tx.execute(
            "UPDATE drafts
             SET dirty=(updated<>?3), remote_synced_at=unixepoch()
             WHERE id=?1 AND account=?2",
            params![draft_id, account, revision],
        )?;
        if updated == 0 {
            tx.execute(
                "INSERT OR IGNORE INTO gmail_rest_draft_deletions(account, remote_draft_id)
                 VALUES(?1, ?2)",
                params![account, remote_draft_id],
            )?;
            tx.execute(
                "DELETE FROM gmail_rest_drafts WHERE account=?1 AND draft_id=?2",
                params![account, draft_id],
            )?;
        } else {
            tx.execute(
                "INSERT INTO gmail_rest_drafts(account, draft_id, remote_draft_id, remote_message_id, synced_revision)
                 VALUES(?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(account, draft_id) DO UPDATE SET
                     remote_draft_id=excluded.remote_draft_id,
                     remote_message_id=excluded.remote_message_id,
                     synced_revision=excluded.synced_revision",
                params![account, draft_id, remote_draft_id, remote_message_id, revision],
            )?;
        }
        tx.execute(
            "DELETE FROM draft_uploads WHERE account=?1 AND mailbox='DRAFT' AND message_id=?2",
            params![account, message_id],
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// Clear `draft_uploads` records that were still absent after a complete
    /// scan of Gmail's remote drafts, allowing interrupted pre-creation uploads
    /// to retry cleanly on the next upload pass.
    pub fn clear_unmatched_gmail_rest_draft_uploads(
        &self,
        account: &str,
        message_ids: &[String],
    ) -> Result<()> {
        if message_ids.is_empty() {
            return Ok(());
        }
        let ids_json = serde_json::to_string(message_ids)?;
        self.connection.execute(
            "DELETE FROM draft_uploads
             WHERE account=?1 AND mailbox='DRAFT' AND state='unknown'
               AND message_id IN (SELECT value FROM json_each(?2))",
            params![account, ids_json],
        )?;
        Ok(())
    }

    /// Import or refresh a remote Gmail draft into the local composer drafts
    /// table without overwriting dirty local edits or resurrecting locally
    /// deleted drafts.
    pub fn import_gmail_rest_draft(
        &mut self,
        draft: &Draft,
        remote_draft_id: &str,
        remote_message_id: &str,
    ) -> Result<()> {
        let tx = self.connection.transaction()?;
        let pending_delete: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM gmail_rest_draft_deletions WHERE account=?1 AND remote_draft_id=?2)",
            params![draft.account, remote_draft_id],
            |r| r.get(0),
        )?;
        if pending_delete {
            return Ok(());
        }
        let existing: Option<(String, bool)> = tx
            .query_row(
                "SELECT g.draft_id, d.dirty FROM gmail_rest_drafts g
                 JOIN drafts d ON d.id=g.draft_id AND d.account=g.account
                 WHERE g.account=?1 AND g.remote_draft_id=?2",
                params![draft.account, remote_draft_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        match existing {
            Some((_, true)) => {
                // Local draft has unsynced edits; do not clobber them.
            },
            Some((existing_id, false)) => {
                let mut updated = draft.clone();
                updated.id = existing_id.clone();
                Self::persist_draft(&tx, &updated)?;
                tx.execute(
                    "UPDATE drafts SET dirty=0, remote_synced_at=unixepoch() WHERE id=?1 AND account=?2",
                    params![existing_id, draft.account],
                )?;
                tx.execute(
                    "UPDATE gmail_rest_drafts SET remote_message_id=?3
                     WHERE account=?1 AND draft_id=?2",
                    params![draft.account, existing_id, remote_message_id],
                )?;
            },
            None => {
                Self::persist_draft(&tx, draft)?;
                tx.execute(
                    "UPDATE drafts SET dirty=0, remote_synced_at=unixepoch() WHERE id=?1 AND account=?2",
                    params![draft.id, draft.account],
                )?;
                tx.execute(
                    "INSERT INTO gmail_rest_drafts(account, draft_id, remote_draft_id, remote_message_id, synced_revision)
                     VALUES(?1, ?2, ?3, ?4, 0)
                     ON CONFLICT(account, remote_draft_id) DO UPDATE SET
                         draft_id=excluded.draft_id,
                         remote_message_id=excluded.remote_message_id",
                    params![draft.account, draft.id, remote_draft_id, remote_message_id],
                )?;
            },
        }
        tx.commit()?;
        Ok(())
    }

    /// Retire clean local drafts whose remote Gmail draft disappeared.
    /// Removes the binding before deleting the `drafts` row so the
    /// `gmail_rest_draft_cleanup` trigger does not queue a redundant remote delete.
    pub fn retire_missing_gmail_rest_drafts(
        &mut self,
        account: &str,
        live_remote_ids: &[String],
    ) -> Result<()> {
        let live_json = serde_json::to_string(live_remote_ids)?;
        let tx = self.connection.transaction()?;
        let vanished: Vec<(String, bool)> = {
            let mut q = tx.prepare(
                "SELECT g.draft_id, COALESCE(d.dirty, 0) FROM gmail_rest_drafts g
                 LEFT JOIN drafts d ON d.id=g.draft_id AND d.account=g.account
                 WHERE g.account=?1
                   AND g.remote_draft_id NOT IN (SELECT value FROM json_each(?2))",
            )?;
            q.query_map(params![account, live_json], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        for (draft_id, dirty) in vanished {
            tx.execute(
                "DELETE FROM gmail_rest_drafts WHERE account=?1 AND draft_id=?2",
                params![account, draft_id],
            )?;
            if !dirty {
                tx.execute(
                    "DELETE FROM drafts WHERE account=?1 AND id=?2 AND dirty=0",
                    params![account, draft_id],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn gmail_rest_draft_deletions(&self, account: &str) -> Result<Vec<(i64, String)>> {
        let mut q = self.connection.prepare_cached(
            "SELECT id, remote_draft_id FROM gmail_rest_draft_deletions
             WHERE account=?1 ORDER BY id LIMIT 100",
        )?;
        q.query_map([account], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()
            .map_err(Into::into)
    }

    pub fn finish_gmail_rest_draft_deletion(&self, id: i64) -> Result<()> {
        self.connection
            .execute("DELETE FROM gmail_rest_draft_deletions WHERE id=?1", [id])?;
        Ok(())
    }
}
