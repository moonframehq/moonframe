//! Reversible agent action records (`act_*`), single-transaction atomic undo
//! execution, and per-occurrence pre-mutation snapshot helpers on [`Archive`].

use {
    super::{ACTION_ID_PREFIX, AgentActionRecord, generate_prefixed_id, valid_action_id},
    crate::{Archive, Draft, Error, MoveRecord, Result},
    moonmail_core::{MessageId, canonical_keyword},
    rusqlite::{Connection, OptionalExtension, params},
};

/// Transactional undo operation committed atomically with `agent_actions.undone_at`.
#[derive(Clone, Debug)]
pub enum StoreUndoOp {
    /// Restore exact per-occurrence `seen` or `flagged` values `(mailbox_id, message_id, value)`.
    OccurrenceFlags {
        flag: String,
        prior: Vec<(i64, MessageId, bool)>,
    },
    /// Restore exact per-occurrence keyword membership `(mailbox_id, message_id, had_keyword)`.
    Keywords {
        keyword: String,
        prior: Vec<(i64, MessageId, bool)>,
    },
    /// Reverse a batch of server-backed and/or local moves atomically.
    Moves { entries: Vec<MoveRecord> },
    /// Delete a newly created draft and expire any pending open/send requests.
    DraftCreated { draft_id: String },
    /// Restore a draft's previous snapshot, optionally expiring pending send requests.
    DraftRestore {
        draft: Box<Draft>,
        expire_send: bool,
    },
}

impl Archive {
    /// Record a typed `act_*` action linked to an activity log entry.
    pub fn record_agent_action(
        &self,
        activity_id: i64,
        agent_id: Option<&str>,
        tool: &str,
        account: &str,
        undo_payload: Option<&str>,
    ) -> Result<String> {
        insert_agent_action_in_tx(
            &self.connection,
            activity_id,
            agent_id,
            tool,
            account,
            undo_payload,
        )
    }

    /// All non-empty account identifiers present across mailboxes, messages,
    /// drafts, outbox, and mail events (used to expand wildcard `*` grants).
    pub fn distinct_accounts(&self) -> Result<Vec<String>> {
        let mut stmt = self.connection.prepare(
            "SELECT DISTINCT account FROM (
                SELECT account FROM mailboxes
                UNION SELECT account FROM messages
                UNION SELECT account FROM drafts
                UNION SELECT account FROM outbox
                UNION SELECT account FROM mail_events
             ) WHERE TRIM(account) != '' ORDER BY account",
        )?;
        Ok(stmt
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Look up one recorded agent action by its `act_*` ID.
    pub fn agent_action(&self, action_id: &str) -> Result<Option<AgentActionRecord>> {
        if !valid_action_id(action_id) {
            return Ok(None);
        }
        Ok(self
            .connection
            .query_row(
                "SELECT action_id,activity_id,agent_id,tool,account,reversible,undo_payload,undone_at,undone_by
                 FROM agent_actions WHERE action_id=?1",
                [action_id],
                |row| {
                    Ok(AgentActionRecord {
                        action_id: row.get(0)?,
                        activity_id: row.get(1)?,
                        agent_id: row.get(2)?,
                        tool: row.get(3)?,
                        account: row.get(4)?,
                        reversible: row.get::<_, i64>(5)? != 0,
                        undo_payload: row.get(6)?,
                        undone_at: row.get(7)?,
                        undone_by: row.get(8)?,
                    })
                },
            )
            .optional()?)
    }

    /// Claim `action_id` and execute `op` inside ONE SQLite transaction.
    /// If any item in `op` fails (e.g. a batch move still running or unsynced),
    /// the entire transaction rolls back cleanly so a later retry can succeed.
    pub fn execute_atomic_undo(
        &mut self,
        action_id: &str,
        undone_by: &str,
        op: &StoreUndoOp,
    ) -> Result<String> {
        if !valid_action_id(action_id) {
            return Err(Error::Invalid("Invalid action ID"));
        }
        let tx = self.connection.transaction()?;
        let changed = tx.execute(
            "UPDATE agent_actions SET undone_at=unixepoch(), undone_by=?2
             WHERE action_id=?1 AND reversible=1 AND undone_at IS NULL",
            params![action_id, undone_by],
        )?;
        if changed == 0 {
            return Err(Error::Invalid(
                "Action was already undone or not reversible",
            ));
        }
        let summary = apply_undo_in_tx(&tx, op)?;
        tx.commit()?;
        Ok(summary)
    }

    /// Snapshot exact per-occurrence flag values `(mailbox_id, message_id, value)`
    /// before mutating `seen` or `flagged`.
    pub fn message_occurrence_flag_states(
        &self,
        ids: &[MessageId],
        flag: &str,
    ) -> Result<Vec<(i64, MessageId, bool)>> {
        let column = flag_column(flag)?;
        let sql = format!(
            "SELECT mailbox_id, {column} FROM occurrences WHERE message_id=?1 ORDER BY mailbox_id"
        );
        let mut stmt = self.connection.prepare(&sql)?;
        let mut out = Vec::new();
        for &id in ids {
            let rows = stmt
                .query_map([id.0 as i64], |row| {
                    Ok((row.get::<_, i64>(0)?, id, row.get::<_, i64>(1)? != 0))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            out.extend(rows);
        }
        Ok(out)
    }

    /// Snapshot exact per-occurrence keyword membership `(mailbox_id, message_id, has_keyword)`
    /// before mutating a canonical keyword across a message's copies.
    pub fn message_occurrence_keyword_states(
        &self,
        ids: &[MessageId],
        keyword: &str,
    ) -> Result<Vec<(i64, MessageId, bool)>> {
        let canonical =
            canonical_keyword(keyword).ok_or(Error::Invalid("Invalid IMAP keyword atom"))?;
        let mut stmt = self.connection.prepare(
            "SELECT o.mailbox_id,
                    EXISTS(SELECT 1 FROM occurrence_keywords k
                           WHERE k.mailbox_id=o.mailbox_id AND k.message_id=o.message_id AND k.keyword=?2)
             FROM occurrences o
             WHERE o.message_id=?1
             ORDER BY o.mailbox_id",
        )?;
        let mut out = Vec::new();
        let unique_ids: std::collections::BTreeSet<MessageId> = ids.iter().copied().collect();
        for id in unique_ids {
            let rows = stmt
                .query_map(params![id.0 as i64, &canonical], |row| {
                    Ok((row.get::<_, i64>(0)?, id, row.get::<_, i64>(1)? != 0))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            out.extend(rows);
        }
        Ok(out)
    }

    /// Snapshot exact per-occurrence `seen` values `(mailbox_id, message_id, seen)`
    /// for every live member of a message's thread.
    pub fn thread_occurrence_seen_states(
        &self,
        id: MessageId,
    ) -> Result<Vec<(i64, MessageId, bool)>> {
        let component: i64 = self.connection.query_row(
            "SELECT n.component FROM thread_members t JOIN thread_nodes n ON n.id=t.node_id WHERE t.message_id=?1",
            [id.0 as i64],
            |row| row.get(0),
        )?;
        let mut stmt = self.connection.prepare(
            "SELECT o.mailbox_id, t.message_id, o.seen
             FROM thread_nodes n
             JOIN thread_members t ON t.node_id=n.id
             JOIN occurrences o ON o.message_id=t.message_id
             WHERE n.component=?1
             ORDER BY t.message_id, o.mailbox_id",
        )?;
        Ok(stmt
            .query_map([component], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    MessageId(row.get::<_, i64>(1)? as u64),
                    row.get::<_, i64>(2)? != 0,
                ))
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Live mailbox IDs currently holding `id`.
    pub fn message_mailbox_ids(&self, id: MessageId) -> Result<Vec<i64>> {
        let mut stmt = self.connection.prepare(
            "SELECT DISTINCT mailbox_id FROM occurrences WHERE message_id=?1 ORDER BY mailbox_id",
        )?;
        Ok(stmt
            .query_map([id.0 as i64], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Source mailbox account for a `move_operations` row (used for per-account auth).
    pub fn move_operation_account(&self, id: i64) -> Result<Option<String>> {
        Ok(self
            .connection
            .query_row(
                "SELECT b.account FROM move_operations m JOIN mailboxes b ON b.id=m.source_id WHERE m.id=?1",
                [id],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Account owning a `folder_operations` row.
    pub fn folder_operation_account(&self, id: i64) -> Result<Option<String>> {
        Ok(self
            .connection
            .query_row(
                "SELECT account FROM folder_operations WHERE id=?1",
                [id],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Account owning an `expunge_operations` row.
    pub fn expunge_operation_account(&self, id: i64) -> Result<Option<String>> {
        Ok(self
            .connection
            .query_row(
                "SELECT account FROM expunge_operations WHERE id=?1",
                [id],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Account owning a `keyword_operations` row.
    pub fn keyword_operation_account(&self, id: i64) -> Result<Option<String>> {
        Ok(self
            .connection
            .query_row(
                "SELECT b.account FROM keyword_operations k JOIN mailboxes b ON b.id=k.mailbox_id WHERE k.id=?1",
                [id],
                |row| row.get(0),
            )
            .optional()?)
    }
}

pub(crate) fn insert_agent_action_in_tx(
    conn: &Connection,
    activity_id: i64,
    agent_id: Option<&str>,
    tool: &str,
    account: &str,
    undo_payload: Option<&str>,
) -> Result<String> {
    let action_id = generate_prefixed_id(ACTION_ID_PREFIX);
    let reversible = undo_payload.is_some();
    conn.execute(
        "INSERT INTO agent_actions(action_id,activity_id,agent_id,tool,account,reversible,undo_payload)
         VALUES (?1,?2,?3,?4,?5,?6,?7)",
        params![
            action_id,
            activity_id,
            agent_id,
            tool,
            account,
            i64::from(reversible),
            undo_payload,
        ],
    )?;
    Ok(action_id)
}

fn flag_column(flag: &str) -> Result<&'static str> {
    match flag {
        "seen" => Ok("seen"),
        "flagged" => Ok("flagged"),
        _ => Err(Error::Invalid("unknown flag")),
    }
}

fn apply_undo_in_tx(tx: &Connection, op: &StoreUndoOp) -> Result<String> {
    match op {
        StoreUndoOp::OccurrenceFlags { flag, prior } => {
            let column = flag_column(flag)?;
            let pending = if column == "seen" {
                "want_seen"
            } else {
                "want_star"
            };
            let mut touched = std::collections::BTreeSet::new();
            for &(mailbox_id, message_id, value) in prior {
                let moving: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM move_operations WHERE message_id=?1 AND state IN ('queued','running','unknown'))",
                    [message_id.0 as i64],
                    |row| row.get(0),
                )?;
                if moving {
                    return Err(Error::Invalid(
                        "Finish or cancel pending moves before undoing flags",
                    ));
                }
                tx.execute(
                    "INSERT INTO flag_operations(mailbox_id,epoch,uid,kind,value)
                     SELECT mailbox_id,epoch,uid,?3,?4 FROM occurrences
                     WHERE mailbox_id=?1 AND message_id=?2 AND uid IS NOT NULL
                     ON CONFLICT(mailbox_id,epoch,uid,kind) DO UPDATE SET value=excluded.value",
                    params![mailbox_id, message_id.0 as i64, column, value],
                )?;
                tx.execute(
                    &format!(
                        "UPDATE maildir_files SET {pending}=?3 WHERE mailbox=?1 AND message=?2"
                    ),
                    params![mailbox_id, message_id.0 as i64, value],
                )?;
                tx.execute(
                    &format!(
                        "UPDATE occurrences SET {column}=?3 WHERE mailbox_id=?1 AND message_id=?2"
                    ),
                    params![mailbox_id, message_id.0 as i64, value],
                )?;
                touched.insert(message_id);
            }
            Ok(format!(
                "Undid `{flag}` flag change on {} message(s)",
                touched.len()
            ))
        },
        StoreUndoOp::Keywords { keyword, prior } => {
            let canonical =
                canonical_keyword(keyword).ok_or(Error::Invalid("Invalid IMAP keyword atom"))?;
            let mut touched = std::collections::BTreeSet::new();
            for &(mailbox_id, message_id, had) in prior {
                crate::keywords::set_one_occurrence(tx, mailbox_id, message_id, &canonical, had)?;
                touched.insert(message_id);
            }
            Ok(format!(
                "Undid `{canonical}` tag change on {} message(s)",
                touched.len()
            ))
        },
        StoreUndoOp::Moves { entries } => {
            let mut undone = 0usize;
            for entry in entries {
                if let Some(op_id) = entry.operation_id {
                    crate::moves::undo_move_in_tx(tx, op_id)?;
                    undone += 1;
                } else {
                    crate::moves::transfer_one_detailed(
                        tx,
                        entry.message_id,
                        Some(entry.to_mailbox),
                        entry.from_mailbox,
                        false,
                    )?;
                    undone += 1;
                }
            }
            Ok(format!("Undid move of {undone} message(s)"))
        },
        StoreUndoOp::DraftCreated { draft_id } => {
            tx.execute("DELETE FROM drafts WHERE id=?1", [draft_id])?;
            tx.execute(
                "UPDATE agent_requests SET state='expired',detail='The draft creation was undone'
                 WHERE state='pending' AND kind IN ('open_draft','send') AND target=?1",
                [draft_id],
            )?;
            Ok(format!("Undid creation of draft {draft_id}"))
        },
        StoreUndoOp::DraftRestore { draft, expire_send } => {
            Archive::persist_draft(tx, draft)?;
            if *expire_send {
                tx.execute(
                    "UPDATE agent_requests SET state='expired',detail='The draft edit was undone'
                     WHERE state='pending' AND kind='send' AND target=?1",
                    [&draft.id],
                )?;
            }
            Ok(format!("Restored draft “{}”", draft.subject))
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_undo_is_one_shot_and_rolls_back_on_error() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut archive = Archive::open(dir.path())?;
        let act_id = archive.record_activity(&crate::Call {
            source: "mcp",
            tool: "create_draft",
            writes: true,
            ok: true,
            summary: "Created draft",
        })?;
        let draft = Draft {
            id: "d-atomic".into(),
            account: "alice@example.com".into(),
            recipients: "bob@example.com".into(),
            subject: "Hi".into(),
            body: "Hello".into(),
            ..Default::default()
        };
        archive.save_draft(&draft)?;
        let action_id = archive.record_agent_action(
            act_id,
            Some("agt_1234567890abcdef"),
            "create_draft",
            "alice@example.com",
            Some(r#"{"kind":"draft_created","draft_id":"d-atomic"}"#),
        )?;
        assert!(valid_action_id(&action_id));

        // A failing undo leaves undone_at NULL so a subsequent valid undo succeeds.
        assert!(
            archive
                .execute_atomic_undo(
                    &action_id,
                    "user",
                    &StoreUndoOp::Moves {
                        entries: vec![MoveRecord {
                            message_id: MessageId(999),
                            operation_id: Some(999),
                            from_mailbox: 1,
                            to_mailbox: 2,
                            destination_existed: false,
                        }],
                    },
                )
                .is_err()
        );
        assert!(
            archive
                .agent_action(&action_id)?
                .ok_or(Error::NotFound)?
                .undone_at
                .is_none()
        );

        // Now valid undo succeeds once and second call fails.
        archive.execute_atomic_undo(
            &action_id,
            "user",
            &StoreUndoOp::DraftCreated {
                draft_id: "d-atomic".into(),
            },
        )?;
        assert!(archive.draft("d-atomic")?.is_none());
        assert!(
            archive
                .execute_atomic_undo(
                    &action_id,
                    "user",
                    &StoreUndoOp::DraftCreated {
                        draft_id: "d-atomic".into(),
                    },
                )
                .is_err()
        );
        Ok(())
    }
}
