use {
    crate::{Archive, Error, OperationState, Result, TransferKind},
    moonmail_core::{MailboxRole, MessageId},
    rusqlite::{OptionalExtension, params},
    serde::Serialize,
};

#[derive(Clone, Copy)]
pub enum MoveTarget {
    Folder(i64),
    Role(MailboxRole),
}

#[derive(Clone, Copy)]
enum TransferSource {
    Folder(Option<i64>),
    UnifiedInbox,
}

#[derive(Clone, Debug, Serialize)]
pub struct MoveOperation {
    pub kind: TransferKind,
    pub id: i64,
    pub message_id: MessageId,
    pub subject: String,
    pub account: String,
    pub source_id: i64,
    pub source: String,
    pub destination_id: i64,
    pub destination: String,
    pub epoch: u32,
    pub uid: u32,
    pub state: OperationState,
    pub detail: String,
    /// When it was queued, in Unix seconds.
    pub created: i64,
    /// When it settled, in Unix seconds; none while queued or running.
    pub finished: Option<i64>,
    /// The finished move this one reverses, when Undo queued it.
    pub undo_of: Option<i64>,
    /// The move that reverses this one, unless it was cancelled or failed.
    pub undone_by: Option<i64>,
}

pub(crate) const SELECT: &str = "SELECT o.id,o.message_id,m.subject,s.account,o.source_id,s.name,o.destination_id,d.name,o.epoch,o.uid,o.state,o.detail,o.kind,o.created,o.finished,o.undo_of,
    (SELECT u.id FROM move_operations u WHERE u.undo_of=o.id AND u.state NOT IN ('cancelled','failed') ORDER BY u.id DESC LIMIT 1)
    FROM move_operations o JOIN messages m ON m.id=o.message_id
    JOIN mailboxes s ON s.id=o.source_id JOIN mailboxes d ON d.id=o.destination_id";

/// Exact move provenance returned from the queuing transaction for atomic undo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MoveRecord {
    pub message_id: MessageId,
    pub operation_id: Option<i64>,
    pub from_mailbox: i64,
    pub to_mailbox: i64,
    /// True when a local move merged into an already-present destination copy.
    pub destination_existed: bool,
}

impl Archive {
    /// Queue remote moves or execute local moves, returning exact per-message
    /// provenance (`MoveRecord`) captured inside the same transaction.
    pub fn queue_moves_detailed(
        &mut self,
        ids: &[MessageId],
        source: Option<i64>,
        target: MoveTarget,
    ) -> Result<(usize, Vec<MoveRecord>)> {
        self.queue_transfers_detailed(ids, TransferSource::Folder(source), target, false)
    }

    /// Queue up to 100 explicit messages atomically, preserving the source's
    /// UIDVALIDITY/UID. A grouped row means its representative message only.
    /// Remote occurrences change only when the server confirms; until then
    /// list queries show the message in its destination rather than its
    /// source (see `LEAVING` in queries), and a failed move restores it.
    /// Local (UID-less) messages move within their account in this transaction.
    pub fn queue_moves(
        &mut self,
        ids: &[MessageId],
        source: Option<i64>,
        target: MoveTarget,
    ) -> Result<usize> {
        self.queue_transfers(ids, TransferSource::Folder(source), target, false)
    }

    /// Same source/account and durable-outcome rules as moves. Copies retain
    /// source occurrences; local copies preserve an already existing destination.
    pub fn queue_copies(
        &mut self,
        ids: &[MessageId],
        source: Option<i64>,
        target: MoveTarget,
    ) -> Result<usize> {
        self.queue_transfers(ids, TransferSource::Folder(source), target, true)
    }

    /// File each selected message from its own Inbox, in one transaction.
    pub fn queue_inbox_transfers(
        &mut self,
        ids: &[MessageId],
        target: MoveTarget,
        copy: bool,
    ) -> Result<usize> {
        self.queue_transfers(ids, TransferSource::UnifiedInbox, target, copy)
    }

    fn queue_transfers(
        &mut self,
        ids: &[MessageId],
        source: TransferSource,
        target: MoveTarget,
        copy: bool,
    ) -> Result<usize> {
        Ok(self.queue_transfers_detailed(ids, source, target, copy)?.0)
    }

    fn queue_transfers_detailed(
        &mut self,
        ids: &[MessageId],
        source: TransferSource,
        target: MoveTarget,
        copy: bool,
    ) -> Result<(usize, Vec<MoveRecord>)> {
        if ids.is_empty() || ids.len() > 100 {
            return Err(Error::Invalid("Choose between one and 100 messages"));
        }
        // Resolve roles before the transaction; revalidate destination below.
        let mut resolved = Vec::new();
        for id in ids {
            if resolved.iter().any(|(previous, _)| previous == id) {
                continue;
            }
            let (account, gmail): (String, bool) = self.connection.query_row(
                "SELECT account,gm_msgid IS NOT NULL FROM messages WHERE id=?1",
                [id.0 as i64],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            crate::maildir::check_folder_editable(&self.connection, &account)?;
            if gmail && !copy && matches!(target, MoveTarget::Role(MailboxRole::Archive)) {
                let overridden:bool=self.connection.query_row(
                    "SELECT EXISTS(SELECT 1 FROM mailboxes WHERE account=?1 AND user_role='archive')",
                    [&account],|row|row.get(0)
                )?;
                if !overridden {
                    resolved.push((*id, None));
                    continue;
                }
            }
            let destination = match target {
                MoveTarget::Folder(id) => id,
                MoveTarget::Role(role) => self.role_mailbox(&account, role)?,
            };
            resolved.push((*id, Some(destination)));
        }
        let transaction = self.connection.transaction()?;
        let train_moves = !copy
            && transaction.query_row(
                "SELECT enabled AND train FROM spamsieve_settings",
                [],
                |r| r.get::<_, bool>(0),
            )?;
        let mut count = 0;
        let mut records = Vec::new();
        for (id, destination) in resolved {
            let source = match source {
                TransferSource::Folder(source) => source,
                TransferSource::UnifiedInbox => {
                    let sql = format!(
                        "SELECT DISTINCT mailbox_id FROM occurrences WHERE message_id=? AND mailbox_id IN ({}) LIMIT 2",
                        crate::queries::inbox_folders()
                    );
                    let mut statement = transaction.prepare_cached(&sql)?;
                    let mut rows = statement.query([id.0 as i64])?;
                    let folder = rows
                        .next()?
                        .ok_or(Error::Invalid("This message is no longer in the Inbox"))?
                        .get(0)?;
                    if rows.next()?.is_some() {
                        return Err(Error::Invalid("Choose the source Inbox for this message"));
                    }
                    Some(folder)
                },
            };
            let Some(destination) = destination else {
                crate::gmail::queue_label(&transaction, id, "\\Inbox", false)?;
                crate::reply_zero::recompute_message_on(&transaction, "", id)?;
                count += 1;
                continue;
            };
            if train_moves {
                crate::spamsieve::train_move(&transaction, id, source, destination)?;
            }
            if let Some(record) =
                transfer_one_detailed(&transaction, id, source, destination, copy)?
            {
                count += 1;
                records.push(record);
            }
        }
        transaction.commit()?;
        Ok((count, records))
    }

    pub fn has_queued_moves(&self, account: &str) -> Result<bool> {
        Ok(self.connection.query_row("SELECT EXISTS(SELECT 1 FROM move_operations m JOIN mailboxes b ON b.id=m.source_id WHERE b.account=?1 AND m.state='queued')",[account],|row|row.get(0))?)
    }

    pub fn has_pending_move(&self, id: MessageId) -> Result<bool> {
        Ok(self.connection.query_row("SELECT EXISTS(SELECT 1 FROM move_operations WHERE message_id=?1 AND state IN ('queued','running','unknown'))", [id.0 as i64], |row| row.get(0))?)
    }

    pub fn unresolved_move_count(&self) -> Result<u64> {
        Ok(self.connection.query_row("SELECT COUNT(*) FROM move_operations WHERE state IN ('queued','running','unknown','failed')", [], |row|row.get::<_,i64>(0))? as u64)
    }

    /// Bounded UI history; unresolved work sorts ahead of completed history.
    pub fn move_operations(&self) -> Result<Vec<MoveOperation>> {
        self.read_moves(&format!("{SELECT} ORDER BY (o.state IN ('queued','running','unknown','failed')) DESC,o.id DESC LIMIT 100"), None)
    }

    /// A sync processes one bounded batch; additional queued work remains durable.
    pub fn pending_moves(&self, account: &str) -> Result<Vec<MoveOperation>> {
        self.read_moves(
            &format!("{SELECT} WHERE s.account=?1 AND o.state='queued' ORDER BY o.id LIMIT 100"),
            Some(account),
        )
    }

    pub(crate) fn read_moves(
        &self,
        sql: &str,
        account: Option<&str>,
    ) -> Result<Vec<MoveOperation>> {
        let mut statement = self.connection.prepare(sql)?;
        let rows = statement.query_map(rusqlite::params_from_iter(account), |row| {
            Ok(MoveOperation {
                kind: row.get(12)?,
                id: row.get(0)?,
                message_id: MessageId(row.get::<_, i64>(1)? as u64),
                subject: row.get(2)?,
                account: row.get(3)?,
                source_id: row.get(4)?,
                source: row.get(5)?,
                destination_id: row.get(6)?,
                destination: row.get(7)?,
                epoch: row.get(8)?,
                uid: row.get(9)?,
                state: row.get(10)?,
                detail: row.get(11)?,
                created: row.get(13)?,
                finished: row.get(14)?,
                undo_of: row.get(15)?,
                undone_by: row.get(16)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Claim only immediately before remote dispatch. Cancellation wins if it
    /// commits first. A lost response or crash after this point is never retried.
    pub fn claim_move(&self, id: i64) -> Result<bool> {
        Ok(self.connection.execute(
            "UPDATE move_operations SET state='running',detail='' WHERE id=?1 AND state='queued'",
            [id],
        )? == 1)
    }

    pub fn fail_queued_move(&self, id: i64, detail: &str) -> Result<()> {
        let message: Option<i64> = self
            .connection
            .query_row(
                "UPDATE move_operations SET state='failed',detail=?2,finished=unixepoch() WHERE id=?1 AND state='queued' RETURNING message_id",
                params![id, detail],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(message) = message {
            crate::reply_zero::recompute_message_on(
                &self.connection,
                "",
                MessageId(message as u64),
            )?;
        }
        Ok(())
    }

    /// Record the destination UID the server reported, before any source
    /// deletion. A crash still recovers as unknown; this receipt is evidence,
    /// never permission to retry. Undo uses it to find the exact copy.
    pub fn record_move_copy(&self, id: i64, epoch: u32, uid: u32) -> Result<()> {
        if epoch == 0 || uid == 0 {
            return Err(Error::Invalid("Invalid destination copy receipt"));
        }
        if self.connection.execute(
            "UPDATE move_operations SET detail=?2,destination_epoch=?3,destination_uid=?4 WHERE id=?1 AND state='running'",
            params![
                id,
                format!("Server reported destination UIDVALIDITY {epoch}, UID {uid}. "),
                epoch,
                uid
            ],
        )? != 1
        {
            return Err(Error::Invalid("Move is no longer running"));
        }
        Ok(())
    }

    /// Acknowledged remote moves retire only the exact original occurrence.
    /// Destination mail is downloaded during normal sync; immutable bytes remain.
    pub fn finish_move(&mut self, id: i64, state: OperationState, detail: &str) -> Result<()> {
        if !matches!(
            state,
            OperationState::Done | OperationState::Unknown | OperationState::Failed
        ) {
            return Err(Error::Invalid("invalid move result"));
        }
        let transaction = self.connection.transaction()?;
        let operation = transaction.query_row("SELECT source_id,epoch,uid,message_id,kind FROM move_operations WHERE id=?1 AND state='running'", [id], |row| Ok((row.get::<_,i64>(0)?,row.get::<_,u32>(1)?,row.get::<_,u32>(2)?,row.get::<_,i64>(3)?,row.get::<_,TransferKind>(4)?))).optional()?;
        if let Some((source, epoch, uid, message, kind)) = operation {
            if state == OperationState::Done && kind == TransferKind::Move {
                transaction.execute("DELETE FROM occurrences WHERE mailbox_id=?1 AND epoch=?2 AND uid=?3 AND message_id=?4", params![source,epoch,uid,message])?;
                transaction.execute(
                    "DELETE FROM flag_operations WHERE mailbox_id=?1 AND epoch=?2 AND uid=?3",
                    params![source, epoch, uid],
                )?;
            }
            transaction.execute(
                "UPDATE move_operations SET state=?2,detail=detail || ?3,finished=unixepoch() WHERE id=?1 AND state='running'",
                params![id, state, detail],
            )?;
            crate::reply_zero::recompute_message_on(&transaction, "", MessageId(message as u64))?;
        }
        transaction.commit()?;
        Ok(())
    }

    pub fn cancel_move(&self, id: i64) -> Result<()> {
        let message: i64 = self
            .connection
            .query_row(
                "UPDATE move_operations SET state='cancelled',detail='Cancelled before dispatch',finished=unixepoch() WHERE id=?1 AND state IN ('queued','failed') RETURNING message_id",
                [id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or(Error::Invalid("Only queued or failed moves can be cancelled"))?;
        crate::reply_zero::recompute_message_on(&self.connection, "", MessageId(message as u64))?;
        Ok(())
    }

    /// Undo a move from Mail Operations and return the folder the message
    /// goes back to. A queued move is cancelled, so nothing reaches the
    /// server. A finished move queues the reverse move, which the next Sync
    /// uploads; the message lists in its old folder at once. Failed,
    /// uncertain and copy operations are refused: their source is intact or
    /// their outcome needs a person to check.
    ///
    /// The server gives the moved copy a new UID, and a plain IMAP sync
    /// records it as a new local message, so Undo must find that copy
    /// without moving a different message: the destination UID the server
    /// reported; else the same message, where its identity survives a move
    /// (Gmail, JMAP); else the one copy there with identical bytes. Several
    /// identical copies are refused, and so is a copy sync has not seen yet.
    pub fn undo_move(&mut self, id: i64) -> Result<String> {
        let transaction = self.connection.transaction()?;
        let source_name = undo_move_in_tx(&transaction, id)?;
        transaction.commit()?;
        Ok(source_name)
    }

    pub fn dismiss_unknown_move(&self, id: i64) -> Result<()> {
        if self.connection.execute("UPDATE move_operations SET state='dismissed',detail='Uncertain result reviewed by user; no retry was sent',finished=unixepoch() WHERE id=?1 AND state='unknown'", [id])? == 0 {
            return Err(Error::Invalid("Move is not awaiting outcome review"));
        }
        Ok(())
    }

    /// The Message-ID header of `id`, without angle brackets, when it has one.
    pub fn message_rfc_id(&self, id: MessageId) -> Result<Option<String>> {
        let rfc: Option<String> = self
            .connection
            .query_row(
                "SELECT rfc_id FROM messages WHERE id=?1",
                [id.0 as i64],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        Ok(rfc
            .map(|id| {
                id.trim()
                    .trim_start_matches('<')
                    .trim_end_matches('>')
                    .to_owned()
            })
            .filter(|id| !id.is_empty()))
    }

    /// Settle a queued transfer whose source UID the server no longer holds
    /// (same UIDVALIDITY): `done` when it is already in the destination, else
    /// `failed`. Nothing was sent. The server's answer is authoritative, so the
    /// stale source occurrence and its pending flags go now rather than at the
    /// next folder scan, and a failed move does not reappear in its source.
    pub fn settle_vanished_move(
        &mut self,
        id: i64,
        state: OperationState,
        detail: &str,
    ) -> Result<()> {
        if !matches!(state, OperationState::Done | OperationState::Failed) {
            return Err(Error::Invalid("invalid move result"));
        }
        let transaction = self.connection.transaction()?;
        let operation = transaction
            .query_row(
                "SELECT source_id,epoch,uid,message_id FROM move_operations WHERE id=?1 AND state='queued'",
                [id],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, u32>(1)?, row.get::<_, u32>(2)?, row.get::<_, i64>(3)?)),
            )
            .optional()?;
        if let Some((source, epoch, uid, message)) = operation {
            transaction.execute(
                "DELETE FROM occurrences WHERE mailbox_id=?1 AND epoch=?2 AND uid=?3 AND message_id=?4",
                params![source, epoch, uid, message],
            )?;
            transaction.execute(
                "DELETE FROM flag_operations WHERE mailbox_id=?1 AND epoch=?2 AND uid=?3",
                params![source, epoch, uid],
            )?;
            transaction.execute(
                "UPDATE move_operations SET state=?2,detail=?3,finished=unixepoch() WHERE id=?1 AND state='queued'",
                params![id, state, detail],
            )?;
            crate::reply_zero::recompute_message_on(&transaction, "", MessageId(message as u64))?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// Startup only, under the archive's application lock; never on worker open.
    pub fn recover_interrupted_moves(&self) -> Result<()> {
        self.connection.execute("UPDATE move_operations SET state='unknown',detail=detail || 'Interrupted during move. Sync and inspect source/destination before dismissing.',finished=unixepoch() WHERE state='running'", [])?;
        Ok(())
    }
}

/// The destination copy of a finished move; see [`Archive::undo_move`].
fn moved_copy(
    transaction: &rusqlite::Connection,
    message: i64,
    destination: i64,
    reported: Option<(u32, u32)>,
) -> Result<MessageId> {
    const UNSEEN: Error =
        Error::Invalid("Moonmail has not seen this message in its new folder yet; Sync, then Undo");
    if let Some((epoch, uid)) = reported {
        let copy = transaction
            .query_row(
                "SELECT message_id FROM occurrences WHERE mailbox_id=?1 AND epoch=?2 AND uid=?3",
                params![destination, epoch, uid],
                |row| row.get::<_, i64>(0),
            )
            .optional()?;
        return copy.map(|id| MessageId(id as u64)).ok_or(UNSEEN);
    }
    let same: bool = transaction.query_row(
        "SELECT EXISTS(SELECT 1 FROM occurrences WHERE mailbox_id=?1 AND message_id=?2)",
        params![destination, message],
        |row| row.get(0),
    )?;
    if same {
        return Ok(MessageId(message as u64));
    }
    let mut statement = transaction.prepare(
        "SELECT m.id FROM messages origin JOIN occurrences o ON o.mailbox_id=?2
         JOIN messages m ON m.id=o.message_id AND m.account=origin.account AND m.blob=origin.blob
         WHERE origin.id=?1 LIMIT 2",
    )?;
    let copies = statement
        .query_map(params![message, destination], |row| row.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    match copies[..] {
        [copy] => Ok(MessageId(copy as u64)),
        [] => Err(UNSEEN),
        _ => Err(Error::Invalid(
            "Several identical copies are in that folder; move the right one back yourself",
        )),
    }
}

pub(crate) fn undo_move_in_tx(transaction: &rusqlite::Connection, id: i64) -> Result<String> {
    let operation = transaction
        .query_row(
            "SELECT o.message_id,o.source_id,o.destination_id,s.name,o.kind,o.state,
             EXISTS(SELECT 1 FROM move_operations u WHERE u.undo_of=o.id AND u.state NOT IN ('cancelled','failed')),
             o.destination_epoch,o.destination_uid
             FROM move_operations o JOIN mailboxes s ON s.id=o.source_id WHERE o.id=?1",
            [id],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, TransferKind>(4)?,
                    row.get::<_, OperationState>(5)?,
                    row.get::<_, bool>(6)?,
                    row.get::<_, Option<u32>>(7)?,
                    row.get::<_, Option<u32>>(8)?,
                ))
            },
        )
        .optional()?
        .ok_or(Error::NotFound)?;
    let (message, source, destination, source_name, kind, state, undone, epoch, uid) = operation;
    if state == OperationState::Queued {
        transaction.execute(
            "UPDATE move_operations SET state='cancelled',detail='Undone before dispatch',finished=unixepoch() WHERE id=?1 AND state='queued'",
            [id],
        )?;
        return Ok(source_name);
    }
    if state == OperationState::Cancelled {
        return Ok(source_name);
    }
    if kind != TransferKind::Move {
        return Err(Error::Invalid(
            "A copy left the original in place; move or delete the copy instead",
        ));
    }
    if state != OperationState::Done {
        return Err(Error::Invalid(
            "Only queued or finished moves can be undone; the message never left a failed move's folder",
        ));
    }
    if undone {
        return Err(Error::Invalid("This move is already undone"));
    }
    let copy = moved_copy(transaction, message, destination, epoch.zip(uid))?;
    let train = transaction.query_row(
        "SELECT enabled AND train FROM spamsieve_settings",
        [],
        |r| r.get::<_, bool>(0),
    )?;
    if train {
        crate::spamsieve::train_move(transaction, copy, Some(destination), source)?;
    }
    if let Some(record) =
        transfer_one_detailed(transaction, copy, Some(destination), source, false)?
        && let Some(reverse_id) = record.operation_id
    {
        transaction.execute(
            "UPDATE move_operations SET undo_of=?1 WHERE id=?2",
            params![id, reverse_id],
        )?;
    }
    Ok(source_name)
}

pub(crate) fn transfer_one(
    transaction: &rusqlite::Connection,
    id: MessageId,
    source: Option<i64>,
    destination: i64,
    copy: bool,
) -> Result<bool> {
    Ok(transfer_one_detailed(transaction, id, source, destination, copy)?.is_some())
}

pub(crate) fn transfer_one_detailed(
    transaction: &rusqlite::Connection,
    id: MessageId,
    source: Option<i64>,
    destination: i64,
    copy: bool,
) -> Result<Option<MoveRecord>> {
    let mut statement = transaction.prepare("SELECT o.mailbox_id,o.epoch,o.uid,o.seen,o.flagged,b.account FROM occurrences o JOIN mailboxes b ON b.id=o.mailbox_id WHERE o.message_id=?1 AND b.active=1 AND b.selectable=1 AND (?2 IS NULL OR o.mailbox_id=?2) LIMIT 2")?;
    let origins = statement
        .query_map(params![id.0 as i64, source], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, u32>(1)?,
                row.get::<_, Option<u32>>(2)?,
                row.get::<_, bool>(3)?,
                row.get::<_, bool>(4)?,
                row.get::<_, String>(5)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if origins.len() != 1 {
        return Err(Error::Invalid(
            "Choose the message's source folder before moving it",
        ));
    }
    let (source, epoch, uid, seen, flagged, account) = &origins[0];
    crate::maildir::check_folder_editable(transaction, account)?;
    let editing:bool=transaction.query_row("SELECT EXISTS(SELECT 1 FROM folder_operations WHERE account=?1 AND state IN ('queued','running','unknown'))",[account],|row|row.get(0))?;
    if editing {
        return Err(Error::Invalid(
            "Finish, cancel, or review the pending folder operation before moving messages",
        ));
    }
    let valid: bool = transaction.query_row("SELECT EXISTS(SELECT 1 FROM mailboxes WHERE id=?1 AND account=?2 AND active=1 AND selectable=1)", params![destination,account], |row| row.get(0))?;
    if !valid {
        return Err(Error::Invalid(
            "Move destination must be an active folder in the same account",
        ));
    }
    if *source == destination {
        return Ok(None);
    }
    let pending: bool = transaction.query_row("SELECT EXISTS(SELECT 1 FROM move_operations WHERE message_id=?1 AND state IN ('queued','running','unknown'))", [id.0 as i64], |row| row.get(0))?;
    if pending {
        return Err(Error::Invalid(
            "Message already has a pending or uncertain move; inspect Mail operations",
        ));
    }
    let (operation_id, destination_existed) = if let Some(uid) = uid {
        transaction.execute("INSERT INTO move_operations(message_id,source_id,destination_id,epoch,uid,state,kind) VALUES (?1,?2,?3,?4,?5,'queued',?6)", params![id.0 as i64,source,destination,epoch,uid,if copy { TransferKind::Copy } else { TransferKind::Move }])?;
        (Some(transaction.last_insert_rowid()), false)
    } else {
        let present: bool = transaction.query_row(
            "SELECT EXISTS(SELECT 1 FROM occurrences WHERE mailbox_id=?1 AND message_id=?2)",
            params![destination, id.0 as i64],
            |r| r.get(0),
        )?;
        let conflict = if copy {
            "DO NOTHING"
        } else {
            "DO UPDATE SET seen=excluded.seen,flagged=excluded.flagged"
        };
        let changed=transaction.execute(&format!("INSERT INTO occurrences(mailbox_id,message_id,epoch,uid,seen,flagged) VALUES (?1,?2,0,NULL,?3,?4) ON CONFLICT(mailbox_id,message_id) {conflict}"), params![destination,id.0 as i64,seen,flagged])?;
        if changed > 0 {
            transaction.execute(
                "DELETE FROM occurrence_keywords WHERE mailbox_id=?1 AND message_id=?2",
                params![destination, id.0 as i64],
            )?;
            transaction.execute("INSERT INTO occurrence_keywords SELECT ?1,message_id,keyword FROM occurrence_keywords WHERE mailbox_id=?2 AND message_id=?3",params![destination,source,id.0 as i64])?;
        }
        if !copy {
            transaction.execute(
                "DELETE FROM occurrences WHERE mailbox_id=?1 AND message_id=?2",
                params![source, id.0 as i64],
            )?;
        }
        if !present {
            crate::rules::on_entry(transaction, destination, id)?;
        }
        (None, present)
    };
    crate::reply_zero::recompute_message_on(transaction, account, id)?;
    Ok(Some(MoveRecord {
        message_id: id,
        operation_id,
        from_mailbox: *source,
        to_mailbox: destination,
        destination_existed,
    }))
}
