use {
    crate::{
        Archive, Error, Result, StoredMime,
        archive::{canonical_address, display_text},
    },
    moonmail_core::{MailboxAddress, MailboxRole, MessageId, ReplyAddresses},
    rusqlite::{OptionalExtension, params},
};

pub struct GmailRestLabel {
    pub remote: String,
    pub path: String,
    pub role: Option<MailboxRole>,
    pub label_type: String,
}

#[derive(Clone, Copy)]
pub struct GmailRestMessageHandle {
    pub uid: u32,
    pub message: Option<MessageId>,
    pub body_fetched: bool,
}

pub struct GmailRestMetadata {
    pub remote_id: String,
    pub thread_id: String,
    pub uid: u32,
    pub subject: String,
    pub sender: String,
    pub address: String,
    pub recipients: String,
    pub from: Vec<MailboxAddress>,
    pub to: Vec<MailboxAddress>,
    pub cc: Vec<MailboxAddress>,
    pub reply_to: Vec<MailboxAddress>,
    pub date: i64,
    pub header_date: Option<i64>,
    pub received_at: i64,
    pub snippet: String,
    pub rfc_id: Option<String>,
    pub in_reply_to: Option<String>,
    pub references: Vec<String>,
    pub labels: Vec<String>,
    pub folders: Vec<i64>,
    pub seen: bool,
    pub flagged: bool,
}

pub struct GmailRestFlag {
    pub id: i64,
    mailbox: i64,
    uid: u32,
    pub remote: String,
    pub kind: String,
    pub value: bool,
}

#[derive(Clone)]
pub struct GmailRestDeletion {
    pub id: i64,
    pub remote_id: String,
    pub label: String,
    pub role: String,
    pub mailbox: Option<i64>,
    pub user_role: bool,
}

fn parse_hex_id(id: &str) -> Option<[u8; 8]> {
    u64::from_str_radix(id, 16).ok().map(u64::to_be_bytes)
}

impl Archive {
    pub fn gmail_rest_state(&self, account: &str) -> Result<(Option<String>, Option<i64>)> {
        let row = self
            .connection
            .prepare_cached(
                "SELECT history_id, window_since FROM gmail_rest_accounts WHERE account=?1",
            )?
            .query_row([account], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        Ok(row.unwrap_or((None, None)))
    }

    pub fn invalidate_gmail_rest(&self, account: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE gmail_rest_accounts SET history_id=NULL, window_since=NULL WHERE account=?1",
            [account],
        )?;
        self.connection
            .execute("DELETE FROM gmail_rest_pending WHERE account=?1", [account])?;
        Ok(())
    }

    pub fn gmail_rest_pending_history(&self, account: &str) -> Result<Option<String>> {
        self.connection
            .prepare_cached("SELECT history_id FROM gmail_rest_pending WHERE account=?1")?
            .query_row([account], |r| r.get(0))
            .optional()
            .map_err(Into::into)
    }

    pub fn set_gmail_rest_pending_history(&self, account: &str, history_id: &str) -> Result<()> {
        self.connection.execute(
            "INSERT INTO gmail_rest_pending(account, history_id) VALUES(?1, ?2)
             ON CONFLICT(account) DO UPDATE SET history_id=excluded.history_id",
            params![account, history_id],
        )?;
        Ok(())
    }

    pub fn update_gmail_rest_window(&self, account: &str, window_since: Option<i64>) -> Result<()> {
        self.connection.execute(
            "INSERT INTO gmail_rest_accounts(account, window_since) VALUES(?1, ?2)
             ON CONFLICT(account) DO UPDATE SET window_since=excluded.window_since",
            params![account, window_since],
        )?;
        Ok(())
    }

    /// Replace the Gmail REST label namespace while preserving stable local
    /// mailbox IDs across label renames.
    pub fn gmail_rest_labels(&mut self, account: &str, labels: &[GmailRestLabel]) -> Result<()> {
        let tx = self.connection.transaction()?;
        tx.execute(
            "INSERT OR IGNORE INTO gmail_rest_accounts(account) VALUES(?1)",
            [account],
        )?;
        tx.execute("UPDATE mailboxes SET active=0 WHERE account=?1", [account])?;
        tx.execute(
            "UPDATE mailboxes SET name=char(0)||'gmail-'||id
             WHERE id IN (SELECT mailbox FROM gmail_rest_labels WHERE account=?1)",
            [account],
        )?;
        for label in labels {
            let existing: Option<i64> = tx
                .query_row(
                    "SELECT mailbox FROM gmail_rest_labels WHERE account=?1 AND remote=?2",
                    params![account, label.remote],
                    |r| r.get(0),
                )
                .optional()?;
            let id = if let Some(id) = existing {
                tx.execute(
                    "UPDATE mailboxes SET name=?2 WHERE id=?1",
                    params![id, label.path],
                )?;
                tx.execute(
                    "UPDATE gmail_rest_labels SET label_type=?2 WHERE mailbox=?1",
                    params![id, label.label_type],
                )?;
                id
            } else {
                let id = tx.query_row(
                    "INSERT INTO mailboxes(account,name) VALUES(?1,?2)
                     ON CONFLICT(account,name) DO UPDATE SET active=1 RETURNING id",
                    params![account, label.path],
                    |r| r.get::<_, i64>(0),
                )?;
                tx.execute(
                    "INSERT INTO gmail_rest_labels(mailbox,account,remote,label_type) VALUES(?1,?2,?3,?4)
                     ON CONFLICT(mailbox) DO UPDATE SET remote=excluded.remote, label_type=excluded.label_type",
                    params![id, account, label.remote, label.label_type],
                )?;
                id
            };
            tx.execute(
                "UPDATE mailboxes SET active=1, selectable=1, epoch=0, delimiter='/', server_role=?2
                 WHERE id=?1",
                params![id, label.role.map(MailboxRole::as_str)],
            )?;
        }
        tx.execute(
            "DELETE FROM occurrences WHERE mailbox_id IN (
                 SELECT id FROM mailboxes WHERE account=?1 AND (active=0 OR occurrences.epoch<>0)
             )",
            [account],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn gmail_rest_label_map(&self, account: &str) -> Result<Vec<(String, i64, String)>> {
        let mut q = self.connection.prepare(
            "SELECT l.remote, b.id, b.name FROM gmail_rest_labels l
             JOIN mailboxes b ON b.id=l.mailbox
             WHERE l.account=?1 AND b.active=1",
        )?;
        q.query_map([account], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()
            .map_err(Into::into)
    }

    pub fn is_gmail_rest_folder(&self, mailbox: i64) -> Result<bool> {
        Ok(self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM gmail_rest_labels WHERE mailbox=?1)",
            [mailbox],
            |r| r.get(0),
        )?)
    }

    /// Resolve a batch of Gmail message IDs in input order, allocating stable
    /// journal UIDs for newly seen IDs.
    pub fn gmail_rest_handles(
        &mut self,
        account: &str,
        remote_ids: &[&str],
    ) -> Result<Vec<GmailRestMessageHandle>> {
        let ids_json = serde_json::to_string(remote_ids)?;
        let mut lookup = self.connection.prepare_cached(
            "SELECT g.uid, m.id, g.body_fetched FROM json_each(?2) q
             LEFT JOIN gmail_rest_messages g ON g.account=?1 AND g.remote=q.value
             LEFT JOIN messages m ON m.account=?1 AND m.origin='gmail:' || q.value
             ORDER BY q.key",
        )?;
        let mut read = || -> rusqlite::Result<Option<Vec<GmailRestMessageHandle>>> {
            lookup
                .query_map(params![account, ids_json], |r| {
                    let uid: Option<u32> = r.get(0)?;
                    let message = r.get::<_, Option<i64>>(1)?.map(|id| MessageId(id as u64));
                    let body_fetched = r.get::<_, Option<bool>>(2)?.unwrap_or(false);
                    Ok(uid.map(|uid| GmailRestMessageHandle {
                        uid,
                        message,
                        body_fetched,
                    }))
                })?
                .collect()
        };
        if let Some(known) = read()? {
            return Ok(known);
        }
        self.connection
            .prepare_cached(
                "INSERT INTO gmail_rest_messages(account,remote)
                 SELECT ?1, q.value FROM json_each(?2) q
                 WHERE NOT EXISTS(
                     SELECT 1 FROM gmail_rest_messages g WHERE g.account=?1 AND g.remote=q.value
                 )
                 ON CONFLICT(account,remote) DO NOTHING",
            )?
            .execute(params![account, ids_json])?;
        read()?.ok_or(Error::Invalid("Missing Gmail REST message handle"))
    }

    pub fn gmail_rest_remote(&self, account: &str, uid: u32) -> Result<String> {
        Ok(self.connection.query_row(
            "SELECT remote FROM gmail_rest_messages WHERE account=?1 AND uid=?2",
            params![account, uid],
            |r| r.get(0),
        )?)
    }

    pub fn gmail_rest_remote_for_message(
        &self,
        account: &str,
        id: MessageId,
    ) -> Result<Option<(String, bool)>> {
        self.connection
            .query_row(
                "SELECT g.remote, g.body_fetched FROM messages m
                 JOIN gmail_rest_messages g ON g.account=m.account AND m.origin='gmail:' || g.remote
                 WHERE m.account=?1 AND m.id=?2",
                params![account, id.0 as i64],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(Into::into)
    }

    /// Look up the Gmail `threadId` of a message referenced by a reply's
    /// `In-Reply-To` or `References` headers so `users.messages.send` keeps
    /// the reply in the original Gmail thread.
    pub fn gmail_rest_thread_for_reply(
        &self,
        account: &str,
        in_reply_to: Option<&str>,
        references: &[String],
    ) -> Result<Option<String>> {
        let mut query = self.connection.prepare_cached(
            "SELECT g.thread_id FROM messages m
             JOIN gmail_rest_messages g ON g.account=m.account AND m.origin='gmail:' || g.remote
             WHERE m.account=?1 AND m.rfc_id=?2 AND g.thread_id<>''
             LIMIT 1",
        )?;
        if let Some(rfc_id) = in_reply_to {
            let trimmed = rfc_id.trim().trim_matches(['<', '>']);
            if !trimmed.is_empty()
                && let Some(thread_id) = query
                    .query_row(params![account, trimmed], |r| r.get::<_, String>(0))
                    .optional()?
            {
                return Ok(Some(thread_id));
            }
        }
        for rfc_id in references.iter().rev() {
            let trimmed = rfc_id.trim().trim_matches(['<', '>']);
            if !trimmed.is_empty()
                && let Some(thread_id) = query
                    .query_row(params![account, trimmed], |r| r.get::<_, String>(0))
                    .optional()?
            {
                return Ok(Some(thread_id));
            }
        }
        Ok(None)
    }

    /// Upsert headers-only metadata and multi-label occurrences in one durable
    /// transaction. Never overwrites a previously downloaded body or blob.
    pub fn upsert_gmail_rest_metadata(
        &mut self,
        account: &str,
        items: &[GmailRestMetadata],
    ) -> Result<Vec<MessageId>> {
        if items.is_empty() {
            return Ok(Vec::new());
        }
        let tx = self.connection.transaction()?;
        let mut ids = Vec::with_capacity(items.len());
        for item in items {
            let origin = format!("gmail:{}", item.remote_id);
            let gm_msgid = parse_hex_id(&item.remote_id);
            let gm_thrid = parse_hex_id(&item.thread_id);
            let labels_json = serde_json::to_string(&item.labels)?;
            tx.prepare_cached(
                "UPDATE gmail_rest_messages SET thread_id=?3 WHERE account=?1 AND remote=?2",
            )?
            .execute(params![account, item.remote_id, item.thread_id])?;
            let existing: Option<(i64, bool)> = tx
                .prepare_cached("SELECT id, blob<>'' FROM messages WHERE account=?1 AND origin=?2")?
                .query_row(params![account, origin], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?;
            let existing = match (existing, gm_msgid) {
                (Some(found), _) => Some(found),
                (None, Some(msgid)) => tx
                    .prepare_cached(
                        "SELECT id, blob<>'' FROM messages WHERE account=?1 AND gm_msgid=?2",
                    )?
                    .query_row(params![account, msgid], |r| Ok((r.get(0)?, r.get(1)?)))
                    .optional()?,
                (None, None) => None,
            };
            let id = if let Some((id, has_blob)) = existing {
                tx.prepare_cached(
                    "UPDATE messages SET origin=?2, gm_msgid=COALESCE(?3, gm_msgid),
                     gm_thrid=COALESCE(?4, gm_thrid), gmail_labels=?5 WHERE id=?1",
                )?
                .execute(params![id, origin, gm_msgid, gm_thrid, labels_json])?;
                if has_blob {
                    tx.prepare_cached(
                        "UPDATE gmail_rest_messages SET body_fetched=1
                         WHERE account=?1 AND remote=?2",
                    )?
                    .execute(params![account, item.remote_id])?;
                }
                id
            } else {
                let thread_key = item
                    .references
                    .first()
                    .or(item.in_reply_to.as_ref())
                    .or(item.rfc_id.as_ref())
                    .map(String::as_str)
                    .unwrap_or(&origin);
                let reply_addresses = ReplyAddresses {
                    from: item.from.clone(),
                    reply_to: item.reply_to.clone(),
                    to: item.to.clone(),
                    cc: item.cc.clone(),
                };
                tx.prepare_cached(
                    "INSERT INTO messages(
                         account, origin, blob, subject, sender, address, recipients, date,
                         snippet, rfc_id, thread_key, references_json, in_reply_to,
                         reply_addresses_json, header_date, received_at, attachments,
                         gm_msgid, gm_thrid, gmail_labels
                     ) VALUES (?1,?2,'',?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,NULL,?16,?17,?18)",
                )?
                .execute(params![
                    account,
                    origin,
                    item.subject,
                    item.sender,
                    item.address,
                    item.recipients,
                    item.date,
                    item.snippet,
                    item.rfc_id,
                    thread_key,
                    serde_json::to_string(&item.references)?,
                    item.in_reply_to,
                    serde_json::to_string(&reply_addresses)?,
                    item.header_date,
                    (item.received_at != 0).then_some(item.received_at),
                    gm_msgid,
                    gm_thrid,
                    labels_json,
                ])?;
                let id = tx.last_insert_rowid();
                tx.prepare_cached("INSERT OR IGNORE INTO bodies VALUES (?1, '', NULL)")?
                    .execute([id])?;
                for (role, addresses) in [("from", &item.from), ("to", &item.to), ("cc", &item.cc)]
                {
                    for address in addresses {
                        tx.prepare_cached("INSERT OR IGNORE INTO addresses VALUES (?1,?2,?3)")?
                            .execute(params![id, role, canonical_address(&address.address)])?;
                    }
                }
                tx.prepare_cached("INSERT INTO changes(message_id) VALUES (?1)")?
                    .execute([id])?;
                crate::thread_graph::update(&tx, id)?;
                id
            };
            let folders_json = serde_json::to_string(&item.folders)?;
            tx.prepare_cached(
                "DELETE FROM occurrences WHERE message_id=?1
                 AND (epoch<>0 OR mailbox_id NOT IN (SELECT value FROM json_each(?2)))",
            )?
            .execute(params![id, folders_json])?;
            for folder in &item.folders {
                let inserted = tx
                    .prepare_cached("INSERT OR IGNORE INTO occurrences VALUES(?1,?2,0,?3,?4,?5)")?
                    .execute(params![folder, id, item.uid, item.seen, item.flagged])?;
                tx.prepare_cached(
                    "UPDATE occurrences SET
                     seen=coalesce((SELECT value FROM flag_operations WHERE mailbox_id=?1 AND epoch=0 AND uid=occurrences.uid AND kind='seen'), ?3),
                     flagged=coalesce((SELECT value FROM flag_operations WHERE mailbox_id=?1 AND epoch=0 AND uid=occurrences.uid AND kind='flagged'), ?4)
                     WHERE mailbox_id=?1 AND message_id=?2",
                )?
                .execute(params![folder, id, item.seen, item.flagged])?;
                if inserted > 0 {
                    crate::rules::on_entry(&tx, *folder, MessageId(id as u64))?;
                }
            }
            crate::reply_zero::recompute_message_on(&tx, account, MessageId(id as u64))?;
            ids.push(MessageId(id as u64));
        }
        tx.commit()?;
        Ok(ids)
    }

    /// Hydrate an existing Gmail REST message row with exact original RFC 5322
    /// bytes already stored in `BlobStore`, without duplicating message rows or
    /// occurrences.
    pub fn hydrate_gmail_rest_raw(
        &mut self,
        account: &str,
        remote_id: &str,
        stored: StoredMime,
    ) -> Result<MessageId> {
        let StoredMime {
            mut parsed,
            hash,
            attachments,
            list,
            subscription,
        } = stored;
        let text = display_text(&mut parsed);
        let snippet = text
            .split_whitespace()
            .flat_map(|word| std::iter::once(' ').chain(word.chars()))
            .skip(1)
            .take(180)
            .collect::<String>();
        let origin = format!("gmail:{remote_id}");
        let tx = self.connection.transaction()?;
        let id: i64 = tx
            .query_row(
                "SELECT id FROM messages WHERE account=?1 AND origin=?2",
                params![account, origin],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(Error::NotFound)?;
        tx.execute(
            "UPDATE messages SET blob=?2, attachments=?3,
             snippet=CASE WHEN snippet='' THEN ?4 ELSE snippet END
             WHERE id=?1",
            params![id, hash, attachments, snippet],
        )?;
        tx.execute(
            "INSERT INTO bodies(message_id, text, html) VALUES(?1, ?2, ?3)
             ON CONFLICT(message_id) DO UPDATE SET text=excluded.text, html=excluded.html",
            params![id, text, parsed.html_body],
        )?;
        tx.execute(
            "UPDATE gmail_rest_messages SET body_fetched=1 WHERE account=?1 AND remote=?2",
            params![account, remote_id],
        )?;
        crate::lists::record(&tx, id, list.as_ref())?;
        crate::subscriptions::record(&tx, id, subscription.as_ref())?;
        crate::reply_zero::recompute_message_on(&tx, account, MessageId(id as u64))?;
        tx.execute("INSERT INTO changes(message_id) VALUES (?1)", [id])?;
        tx.commit()?;
        Ok(MessageId(id as u64))
    }

    /// Atomically commit `historyId`, remove explicitly deleted messages, and
    /// on a completed windowed full sync sweep unseen messages inside the sync
    /// window while preserving older cached messages.
    pub fn checkpoint_gmail_rest(
        &mut self,
        account: &str,
        email_address: Option<&str>,
        history_id: &str,
        window_since: Option<i64>,
        deleted: &[String],
        full_window_seen: Option<&[String]>,
    ) -> Result<()> {
        if let Some(seen) = full_window_seen {
            self.connection.execute_batch(
                "CREATE TEMP TABLE IF NOT EXISTS gmail_rest_seen(id TEXT PRIMARY KEY);
                 DELETE FROM gmail_rest_seen;",
            )?;
            for chunk in seen.chunks(500) {
                let json = serde_json::to_string(chunk)?;
                self.connection.execute(
                    "INSERT OR IGNORE INTO gmail_rest_seen SELECT value FROM json_each(?1)",
                    [json],
                )?;
            }
        }
        let tx = self.connection.transaction()?;
        if full_window_seen.is_some() {
            if let Some(since) = window_since {
                // Keep a 1-day safety margin inside the window boundary so clock
                // skew near the cutoff never sweeps valid older mail.
                let sweep_since = since.saturating_add(86_400);
                tx.execute(
                    "DELETE FROM occurrences WHERE message_id IN (
                         SELECT id FROM messages
                         WHERE account=?1 AND origin LIKE 'gmail:%'
                           AND COALESCE(received_at, date) >= ?2
                           AND substr(origin, 7) NOT IN (SELECT id FROM gmail_rest_seen)
                     )",
                    params![account, sweep_since],
                )?;
            } else {
                tx.execute(
                    "DELETE FROM occurrences WHERE message_id IN (
                         SELECT id FROM messages
                         WHERE account=?1 AND origin LIKE 'gmail:%'
                           AND substr(origin, 7) NOT IN (SELECT id FROM gmail_rest_seen)
                     )",
                    [account],
                )?;
            }
        }
        for id in deleted {
            tx.execute(
                "DELETE FROM occurrences WHERE message_id=(
                     SELECT id FROM messages WHERE account=?1 AND origin='gmail:' || ?2
                 )",
                params![account, id],
            )?;
        }
        let update_window = full_window_seen.is_some();
        tx.execute(
            "INSERT INTO gmail_rest_accounts(account, email_address, history_id, window_since)
             VALUES(?1, ?2, ?3, ?4)
             ON CONFLICT(account) DO UPDATE SET
                 email_address=COALESCE(excluded.email_address, email_address),
                 history_id=excluded.history_id,
                 window_since=CASE WHEN ?5 THEN excluded.window_since ELSE window_since END",
            params![
                account,
                email_address,
                history_id,
                window_since,
                update_window
            ],
        )?;
        if update_window {
            tx.execute("DELETE FROM gmail_rest_pending WHERE account=?1", [account])?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn gmail_rest_flags(
        &self,
        account: &str,
        after: i64,
        limit: u16,
    ) -> Result<Vec<GmailRestFlag>> {
        let mut q = self.connection.prepare_cached(
            "SELECT f.id, f.mailbox_id, f.uid, g.remote, f.kind, f.value
             FROM flag_operations f
             JOIN mailboxes b ON b.id=f.mailbox_id
             JOIN gmail_rest_messages g ON g.uid=f.uid AND g.account=b.account
             WHERE f.id>?1 AND f.epoch=0 AND b.account=?2
             ORDER BY f.id LIMIT ?3",
        )?;
        q.query_map(params![after, account, limit], |r| {
            Ok(GmailRestFlag {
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

    pub fn acknowledge_gmail_rest_flags(&mut self, flags: &[&GmailRestFlag]) -> Result<()> {
        let tx = self.connection.transaction()?;
        {
            let mut delete = tx.prepare_cached(
                "DELETE FROM flag_operations WHERE id=?1 AND mailbox_id=?2 AND epoch=0
                 AND uid=?3 AND kind=?4 AND value=?5",
            )?;
            for flag in flags {
                delete.execute(params![
                    flag.id,
                    flag.mailbox,
                    flag.uid,
                    flag.kind,
                    flag.value
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn gmail_rest_deletions(
        &self,
        account: &str,
        limit: u16,
    ) -> Result<Vec<GmailRestDeletion>> {
        let mut q = self.connection.prepare_cached(
            "SELECT d.id, g.remote, d.remote_folder, d.confirmed_role, b.id, b.user_role IS NOT NULL
             FROM expunge_operations d
             JOIN gmail_rest_messages g ON g.account=d.account AND g.uid=d.uid
             LEFT JOIN gmail_rest_labels l ON l.account=d.account AND l.remote=d.remote_folder
             LEFT JOIN mailboxes b ON b.id=l.mailbox AND b.active AND b.epoch=0
             WHERE d.account=?1 AND d.epoch=0 AND d.state='queued'
               AND (d.remote_folder, d.confirmed_role)=(
                   SELECT remote_folder, confirmed_role FROM expunge_operations
                   WHERE account=?1 AND epoch=0 AND state='queued' ORDER BY id LIMIT 1
               )
             ORDER BY d.id LIMIT ?2",
        )?;
        q.query_map(params![account, limit], |r| {
            Ok(GmailRestDeletion {
                id: r.get(0)?,
                remote_id: r.get(1)?,
                label: r.get(2)?,
                role: r.get(3)?,
                mailbox: r.get(4)?,
                user_role: r.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()
        .map_err(Into::into)
    }

    pub fn claim_gmail_rest_deletions(&mut self, page: &[GmailRestDeletion]) -> Result<Vec<bool>> {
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

    pub fn gmail_rest_missing_bodies(
        &self,
        account: &str,
        limit: usize,
    ) -> Result<Vec<(MessageId, String)>> {
        let mut q = self.connection.prepare_cached(
            "SELECT m.id, g.remote FROM messages m
             JOIN gmail_rest_messages g ON g.account=m.account AND m.origin='gmail:' || g.remote
             WHERE m.account=?1 AND g.body_fetched=0
               AND EXISTS(SELECT 1 FROM occurrences o WHERE o.message_id=m.id)
             ORDER BY m.date DESC, m.id DESC LIMIT ?2",
        )?;
        q.query_map(params![account, limit.min(500) as i64], |r| {
            Ok((MessageId(r.get::<_, i64>(0)? as u64), r.get(1)?))
        })?
        .collect::<rusqlite::Result<_>>()
        .map_err(Into::into)
    }
}
