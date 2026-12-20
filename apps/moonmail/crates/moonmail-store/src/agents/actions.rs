//! Reversible agent action records (`act_*`), one-shot atomic undo claims,
//! and pre-mutation snapshot helpers on [`Archive`].

use {
    super::{ACTION_ID_PREFIX, AgentActionRecord, generate_prefixed_id, valid_action_id},
    crate::{Archive, Error, Result},
    moonmail_core::MessageId,
    rusqlite::{OptionalExtension, params},
};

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
        let action_id = generate_prefixed_id(ACTION_ID_PREFIX);
        let reversible = undo_payload.is_some();
        self.connection.execute(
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

    /// Atomically claim a reversible action for undo so it can run at most once.
    pub fn claim_agent_action_undo(
        &self,
        action_id: &str,
        undone_by: &str,
    ) -> Result<Option<AgentActionRecord>> {
        if !valid_action_id(action_id) {
            return Ok(None);
        }
        let changed = self.connection.execute(
            "UPDATE agent_actions SET undone_at=unixepoch(), undone_by=?2
             WHERE action_id=?1 AND reversible=1 AND undone_at IS NULL",
            params![action_id, undone_by],
        )?;
        if changed == 0 {
            return Ok(None);
        }
        self.agent_action(action_id)
    }

    /// Release an undo claim if executing the reversal failed.
    pub fn unclaim_agent_action_undo(&self, action_id: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE agent_actions SET undone_at=NULL, undone_by=NULL WHERE action_id=?1",
            [action_id],
        )?;
        Ok(())
    }

    /// Snapshot current flag values (`seen` or `flagged`) for messages before mutation.
    pub fn message_flag_states(
        &self,
        ids: &[MessageId],
        flag: &str,
    ) -> Result<Vec<(MessageId, bool)>> {
        let column = match flag {
            "seen" => "seen",
            "flagged" => "flagged",
            _ => return Err(Error::Invalid("unknown flag")),
        };
        let sql = format!("SELECT COALESCE(MAX({column}), 0) FROM occurrences WHERE message_id=?1");
        let mut stmt = self.connection.prepare(&sql)?;
        let mut out = Vec::with_capacity(ids.len());
        for &id in ids {
            let value: i64 = stmt.query_row([id.0 as i64], |row| row.get(0))?;
            out.push((id, value != 0));
        }
        Ok(out)
    }

    /// Snapshot current `seen` values for every live member of a message's thread.
    pub fn thread_seen_states(&self, id: MessageId) -> Result<Vec<(MessageId, bool)>> {
        let component: i64 = self.connection.query_row(
            "SELECT n.component FROM thread_members t JOIN thread_nodes n ON n.id=t.node_id WHERE t.message_id=?1",
            [id.0 as i64],
            |row| row.get(0),
        )?;
        let mut stmt = self.connection.prepare(
            "SELECT t.message_id, COALESCE(MAX(o.seen), 0)
             FROM thread_nodes n
             JOIN thread_members t ON t.node_id=n.id
             JOIN occurrences o ON o.message_id=t.message_id
             WHERE n.component=?1
             GROUP BY t.message_id",
        )?;
        Ok(stmt
            .query_map([component], |row| {
                Ok((
                    MessageId(row.get::<_, i64>(0)? as u64),
                    row.get::<_, i64>(1)? != 0,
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

    /// Highest `move_operations.id` currently recorded (0 when empty).
    pub fn latest_move_operation_id(&self) -> Result<i64> {
        Ok(self.connection.query_row(
            "SELECT COALESCE(MAX(id), 0) FROM move_operations",
            [],
            |row| row.get(0),
        )?)
    }

    /// Move operations created after `after_id` (oldest first).
    pub fn move_operations_after(&self, after_id: i64) -> Result<Vec<(i64, MessageId, i64, i64)>> {
        let mut stmt = self.connection.prepare(
            "SELECT id, message_id, source_id, destination_id
             FROM move_operations WHERE id>?1 ORDER BY id",
        )?;
        Ok(stmt
            .query_map([after_id], |row| {
                Ok((
                    row.get(0)?,
                    MessageId(row.get::<_, i64>(1)? as u64),
                    row.get(2)?,
                    row.get(3)?,
                ))
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Current state of a single `move_operations` row.
    pub fn move_operation_state(&self, id: i64) -> Result<Option<String>> {
        Ok(self
            .connection
            .query_row(
                "SELECT state FROM move_operations WHERE id=?1",
                [id],
                |row| row.get(0),
            )
            .optional()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_action_claim_is_atomic_and_one_shot() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let archive = Archive::open(dir.path())?;
        let act_id = archive.record_activity(&crate::Call {
            source: "mcp",
            tool: "set_flag",
            writes: true,
            ok: true,
            summary: "Marked 1 message(s) read",
        })?;
        let action_id = archive.record_agent_action(
            act_id,
            Some("agt_1234567890abcdef"),
            "set_flag",
            "alice@example.com",
            Some(r#"{"kind":"flags"}"#),
        )?;
        assert!(valid_action_id(&action_id));

        let claimed = archive.claim_agent_action_undo(&action_id, "user")?;
        assert!(claimed.is_some());
        assert!(
            archive
                .claim_agent_action_undo(&action_id, "user")?
                .is_none()
        );

        archive.unclaim_agent_action_undo(&action_id)?;
        assert!(
            archive
                .claim_agent_action_undo(&action_id, "user")?
                .is_some()
        );
        Ok(())
    }
}
